//! The socket server: accepts windows, answers their requests, and tells them
//! what happens to sessions.
//!
//! Driven entirely by GLib's main loop. gio listens and watches for readability;
//! the bytes themselves go through `sendmsg`/`recvmsg`, because descriptors have
//! to travel with them and gio-rs binds neither `UnixFDMessage` nor
//! `UnixInputStream`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gio::prelude::*;
use terminalko_config::{RestartPolicy, Store};
use terminalko_proto::{ContainerSummary, Event, PROTOCOL_VERSION, Request, State};

use crate::agent::{AfterExit, Agent};
use crate::client::write_all;
use crate::launch::Launch;
use crate::session::Spec;
use crate::{fdpass, paths};

/// How often detached sessions are read.
///
/// A timer rather than a descriptor watch because gio-rs binds no way to watch
/// an arbitrary descriptor, and a pty is not a socket. The timer exists only
/// while at least one session is running and detached, so an idle agent and one
/// with only attached sessions both stay quiet.
const PUMP_INTERVAL: Duration = Duration::from_millis(100);

/// How often the idle check runs.
const IDLE_CHECK: Duration = Duration::from_secs(15);

/// How long a request naming a session the configuration does not have yet is
/// put aside before it is looked at again.
///
/// A window writes a new session to GSettings and asks for it to be started in
/// the same breath. A write is visible in another process only once the settings
/// backend has committed it — about ten milliseconds with dconf, a file
/// notification with the keyfile backend — so the first look can miss a session
/// that certainly exists. Windows flush before they ask, which is the real fix;
/// this covers every other writer and every backend, at the price of a pause
/// nobody sees on a path that was going to fail anyway.
const SECOND_LOOK: Duration = Duration::from_millis(150);

/// How often the foreground job of each session is looked up.
///
/// Slow on purpose: this exists to label a session in a sidebar, and a label that
/// updates twice a second is a distraction. One syscall and three small `/proc`
/// reads per running session at this rate is nothing.
const FOREGROUND_CHECK: Duration = Duration::from_secs(2);

/// Whether a request is being handled as it arrived, or after having been put
/// aside once because the session it named was not in the configuration.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    First,
    Second,
}

/// A connected window.
struct Link {
    /// Held so the connection stays open for as long as the link exists.
    _connection: gio::SocketConnection,
    socket: gio::Socket,
    inbound: Vec<u8>,
    alive: bool,
    /// A request put aside for a second look. While one is waiting, nothing else
    /// from this link is handled: a window sends Start and Attach together, and
    /// answering the Attach first would call a session that is still being
    /// started missing.
    deferred: Option<Request>,
}

impl Link {
    fn fd(&self) -> BorrowedFd<'_> {
        self.socket.fd()
    }
}

struct Inner {
    agent: Agent,
    store: Store,
    links: Vec<Rc<RefCell<Link>>>,
    /// Sessions asked to stop, which must not be restarted however they are
    /// configured.
    stopping: HashSet<String>,
    /// What each session was last seen running, so only changes are sent.
    foreground: HashMap<String, (String, bool)>,
    pump: Option<glib::SourceId>,
    idle_since: Option<Instant>,
    idle_timeout: Duration,
    main_loop: Option<glib::MainLoop>,
}

/// The running agent.
#[derive(Clone)]
pub struct Server {
    inner: Rc<RefCell<Inner>>,
}

impl Server {
    /// Builds a server. Nothing is listening until [`Self::listen`] is called.
    #[must_use]
    pub fn new(store: Store, idle_timeout: Duration) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner {
                agent: Agent::new(),
                store,
                links: Vec::new(),
                stopping: HashSet::new(),
                foreground: HashMap::new(),
                pump: None,
                idle_since: Some(Instant::now()),
                idle_timeout,
                main_loop: None,
            })),
        }
    }

    /// Starts listening on `socket_path`.
    ///
    /// # Errors
    ///
    /// If the address is already in use, or the socket cannot be created.
    pub fn listen(&self, socket_path: &Path) -> io::Result<gio::SocketService> {
        let service = gio::SocketService::new();
        let address = gio::UnixSocketAddress::new(socket_path);

        service
            .add_address(
                &address,
                gio::SocketType::Stream,
                gio::SocketProtocol::Default,
                None::<&glib::Object>,
            )
            .map_err(|error| io::Error::other(error.to_string()))?;

        let server = self.clone();
        service.connect_incoming(move |_, connection, _| {
            server.accept(connection.clone());
            // Keep the connection: the server holds it from here on.
            true
        });

        service.start();
        Ok(service)
    }

    /// How long the agent waits before exiting with nothing to do.
    ///
    /// Changing it in preferences applies to the agent that is already running;
    /// otherwise the setting would only take effect the next time one started,
    /// which could be days later.
    pub fn set_idle_timeout(&self, timeout: Duration) {
        self.inner.borrow_mut().idle_timeout = timeout;
    }

    /// Runs until the agent decides it has nothing left to do.
    pub fn run(&self) {
        let main_loop = glib::MainLoop::new(None, false);
        self.inner.borrow_mut().main_loop = Some(main_loop.clone());

        self.start_autostart_sessions();
        self.watch_for_idleness();
        self.watch_foreground_jobs();

        main_loop.run();
    }

    /// Starts every session configured to start by itself.
    fn start_autostart_sessions(&self) {
        let specs = {
            let inner = self.inner.borrow();
            Agent::autostart_specs(&inner.store)
        };

        for spec in specs {
            glib::g_message!("terminalko-agent", "autostarting {}", spec.id);
            if let Err(error) = self.start_session(&spec) {
                glib::g_warning!(
                    "terminalko-agent",
                    "could not autostart {}: {error}",
                    spec.id
                );
            }
        }
    }

    // -- connections --------------------------------------------------------

    fn accept(&self, connection: gio::SocketConnection) {
        let socket = connection.socket();
        let link = Rc::new(RefCell::new(Link {
            _connection: connection,
            socket: socket.clone(),
            inbound: Vec::new(),
            alive: true,
            deferred: None,
        }));

        self.inner.borrow_mut().links.push(link.clone());
        self.inner.borrow_mut().idle_since = None;

        let server = self.clone();
        let watched = link.clone();

        let source = gio::prelude::SocketExtManual::create_source(
            &socket,
            glib::IOCondition::IN | glib::IOCondition::HUP,
            None::<&gio::Cancellable>,
            Some("terminalko-agent client"),
            glib::Priority::DEFAULT,
            move |_, _| {
                server.read_from(&watched);
                if watched.borrow().alive {
                    glib::ControlFlow::Continue
                } else {
                    server.forget_dead_links();
                    glib::ControlFlow::Break
                }
            },
        );

        source.attach(Some(&glib::MainContext::default()));
    }

    fn read_from(&self, link: &Rc<RefCell<Link>>) {
        let mut buffer = [0_u8; 16384];

        loop {
            let outcome = {
                let borrowed = link.borrow();
                fdpass::receive(borrowed.fd(), &mut buffer)
            };

            match outcome {
                Ok(received) if received.is_eof() => {
                    link.borrow_mut().alive = false;
                    return;
                }
                Ok(received) => {
                    link.borrow_mut()
                        .inbound
                        .extend_from_slice(&buffer[..received.bytes]);
                    if received.bytes < buffer.len() {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    glib::g_debug!("terminalko-agent", "read from a window failed: {error}");
                    link.borrow_mut().alive = false;
                    return;
                }
            }
        }

        self.handle_requests(link);
    }

    fn handle_requests(&self, link: &Rc<RefCell<Link>>) {
        loop {
            if link.borrow().deferred.is_some() {
                return;
            }

            let request = {
                let mut borrowed = link.borrow_mut();
                match terminalko_proto::decode::<Request>(&mut borrowed.inbound) {
                    Ok(Some(request)) => request,
                    Ok(None) => return,
                    Err(error) => {
                        glib::g_warning!("terminalko-agent", "malformed request: {error}");
                        borrowed.alive = false;
                        return;
                    }
                }
            };

            self.handle(link, request, Look::First);
        }
    }

    /// Puts a request aside and looks at it again shortly, once.
    ///
    /// See [`SECOND_LOOK`]. Requests behind it stay in the link's buffer, so
    /// order is kept.
    fn look_again(&self, link: &Rc<RefCell<Link>>, request: Request) {
        glib::g_debug!(
            "terminalko-agent",
            "the configuration has no {request:?} yet; looking again in {SECOND_LOOK:?}"
        );
        link.borrow_mut().deferred = Some(request);

        let server = self.clone();
        let link = link.clone();

        glib::timeout_add_local_once(SECOND_LOOK, move || {
            let deferred = link.borrow_mut().deferred.take();
            let Some(request) = deferred else {
                return;
            };

            if !link.borrow().alive {
                return;
            }

            server.handle(&link, request, Look::Second);
            server.handle_requests(&link);
        });
    }

    fn handle(&self, link: &Rc<RefCell<Link>>, request: Request, look: Look) {
        match request {
            Request::Hello { version, pid } => {
                if version != PROTOCOL_VERSION {
                    glib::g_warning!(
                        "terminalko-agent",
                        "window {pid} speaks protocol {version}, this agent speaks {PROTOCOL_VERSION}"
                    );
                    self.send(
                        link,
                        &Event::Error {
                            id: None,
                            message: format!(
                                "this agent speaks protocol {PROTOCOL_VERSION}, not {version}"
                            ),
                        },
                        None,
                    );
                    link.borrow_mut().alive = false;
                    return;
                }

                let reply = Event::Welcome {
                    version: PROTOCOL_VERSION,
                    pid: rustix::process::getpid().as_raw_nonzero().get(),
                };
                self.send(link, &reply, None);
            }

            Request::ListSessions => {
                let sessions = {
                    let inner = self.inner.borrow();
                    inner.agent.describe(&inner.store)
                };
                self.send(link, &Event::Sessions(sessions), None);
            }

            Request::Start { id, spec } => {
                let spec = match spec {
                    Some(spec) => Spec::from(spec),
                    None => {
                        let inner = self.inner.borrow();
                        match Agent::spec_for(&inner.store, &id) {
                            Some(spec) => spec,
                            None => {
                                drop(inner);

                                if look == Look::First {
                                    self.look_again(link, Request::Start { id, spec: None });
                                    return;
                                }

                                self.send(
                                    link,
                                    &Event::Error {
                                        id: Some(id.clone()),
                                        message: "no such session".to_owned(),
                                    },
                                    None,
                                );
                                return;
                            }
                        }
                    }
                };

                // A container that is not running, and was not asked to be
                // started, is said separately: a window can then offer to start
                // it instead of only reporting a failure.
                if let Some((runtime, name, autostart)) = crate::launch::container_of(&spec.launch)
                {
                    if !autostart && !name.is_empty() && !container_is_running(runtime, name) {
                        self.send(
                            link,
                            &Event::ContainerStopped {
                                id: spec.id.clone(),
                                name: name.to_owned(),
                                runtime: runtime.nick().to_owned(),
                            },
                            None,
                        );
                        return;
                    }
                }

                if let Err(error) = self.start_session(&spec) {
                    self.send(
                        link,
                        &Event::Error {
                            id: Some(spec.id.clone()),
                            message: error.to_string(),
                        },
                        None,
                    );
                }
            }

            Request::Attach { id, columns, rows } => {
                // A Start that was put aside is still waiting to run, and this is
                // the Attach that came with it: waiting too is better than saying
                // a session about to exist is not running.
                if look == Look::First && self.inner.borrow().agent.session(&id).is_none() {
                    self.look_again(link, Request::Attach { id, columns, rows });
                    return;
                }

                self.attach(link, &id, columns, rows);
            }

            Request::Detach { id } => {
                {
                    let mut inner = self.inner.borrow_mut();
                    if let Some(session) = inner.agent.session_mut(&id) {
                        session.detach();
                    }
                }
                self.update_pump();
                self.broadcast_state(&id);
            }

            Request::Signal { id, signal } => {
                let inner = self.inner.borrow();
                if let Some(session) = inner.agent.session(&id) {
                    if let Some(signal) = rustix::process::Signal::from_named_raw(signal) {
                        if let Err(error) = session.signal(signal) {
                            glib::g_debug!("terminalko-agent", "signalling {id} failed: {error}");
                        }
                    }
                }
            }

            Request::Stop { id } => {
                self.inner.borrow_mut().stopping.insert(id.clone());
                let inner = self.inner.borrow();
                if let Some(session) = inner.agent.session(&id) {
                    if let Err(error) = session.signal(rustix::process::Signal::HUP) {
                        glib::g_debug!("terminalko-agent", "stopping {id} failed: {error}");
                    }
                }
            }

            Request::StartContainer { id } => {
                let spec = {
                    let inner = self.inner.borrow();
                    Agent::spec_for(&inner.store, &id)
                };

                let Some(mut spec) = spec else {
                    if look == Look::First {
                        self.look_again(link, Request::StartContainer { id });
                        return;
                    }

                    self.send(
                        link,
                        &Event::Error {
                            id: Some(id),
                            message: "no such session".to_owned(),
                        },
                        None,
                    );
                    return;
                };

                // Once, for this attempt only: what the session is configured to
                // do is not changed by asking.
                if let Launch::Container {
                    ref mut autostart, ..
                } = spec.launch
                {
                    *autostart = true;
                }

                if let Err(error) = crate::session::Session::start_container(&spec) {
                    self.send(
                        link,
                        &Event::Error {
                            id: Some(spec.id.clone()),
                            message: error.to_string(),
                        },
                        None,
                    );
                }
            }

            Request::Discover => {
                // Asking the container tools takes a moment; they are only asked
                // when a window is opening a menu, so a brief pause here is
                // better than a background scan nobody wanted.
                let containers = crate::discover::containers()
                    .into_iter()
                    .map(|container| ContainerSummary {
                        runtime: container.runtime.nick().to_owned(),
                        name: container.name,
                        image: container.image,
                        running: container.running,
                    })
                    .collect();

                let event = Event::Discovered {
                    hosts: crate::discover::ssh_hosts(),
                    containers,
                };
                self.send(link, &event, None);
            }

            Request::ReloadConfig => {
                let sessions = {
                    let inner = self.inner.borrow();
                    inner.agent.describe(&inner.store)
                };
                self.send(link, &Event::Sessions(sessions), None);
            }
        }
    }

    fn attach(&self, link: &Rc<RefCell<Link>>, id: &str, columns: u16, rows: u16) {
        let attached = {
            let mut inner = self.inner.borrow_mut();
            match inner.agent.session_mut(id) {
                Some(session) => session
                    .attach(columns, rows)
                    .map(|(descriptor, replay)| (descriptor, replay, session.pid())),
                None => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "the session is not running",
                )),
            }
        };

        match attached {
            Ok((descriptor, replay, pid)) => {
                let cwd = self
                    .inner
                    .borrow()
                    .agent
                    .session(id)
                    .and_then(|session| session.cwd().map(ToOwned::to_owned));

                let event = Event::Attached {
                    id: id.to_owned(),
                    pid,
                    cwd,
                    replay,
                };

                self.send(link, &event, Some(descriptor.as_fd()));
                self.update_pump();
                self.broadcast_state(id);
            }
            Err(error) => {
                self.send(
                    link,
                    &Event::Error {
                        id: Some(id.to_owned()),
                        message: error.to_string(),
                    },
                    None,
                );
            }
        }
    }

    // -- sessions -----------------------------------------------------------

    /// Starts a session and arranges for its exit to be noticed.
    ///
    /// # Errors
    ///
    /// If the child cannot be started.
    pub fn start_session(&self, spec: &Spec) -> io::Result<()> {
        let pid = {
            let mut inner = self.inner.borrow_mut();
            inner.stopping.remove(&spec.id);
            inner.agent.start(spec)?.pid()
        };

        let server = self.clone();
        let id = spec.id.clone();

        // GLib reaps the child and hands over the wait status, so there is one
        // reaper and no race with a manual waitpid.
        glib::child_watch_add_local(glib::Pid(pid), move |_, status| {
            server.session_ended(&id, exit_code(status));
        });

        self.update_pump();
        self.broadcast_state(&spec.id);

        Ok(())
    }

    fn session_ended(&self, id: &str, code: i32) {
        let (decision, spec) = {
            let mut inner = self.inner.borrow_mut();

            let policy = if inner.stopping.remove(id) {
                // An explicit stop overrides configuration.
                RestartPolicy::Never
            } else {
                Agent::policy_for(&inner.store, id)
            };

            let decision = inner.agent.note_exit(id, code, policy);
            let spec = Agent::spec_for(&inner.store, id);
            (decision, spec)
        };

        let will_restart = matches!(decision, AfterExit::RestartIn(_)) && spec.is_some();

        glib::g_message!(
            "terminalko-agent",
            "{id} exited with {code}{}",
            if will_restart { ", restarting" } else { "" }
        );

        self.broadcast(&Event::Exited {
            id: id.to_owned(),
            code,
            will_restart,
        });

        self.update_pump();

        if let (AfterExit::RestartIn(delay), Some(spec)) = (decision, spec) {
            let server = self.clone();
            glib::timeout_add_local_once(delay, move || {
                if let Err(error) = server.start_session(&spec) {
                    glib::g_warning!("terminalko-agent", "could not restart {}: {error}", spec.id);
                }
            });
        }
    }

    /// Keeps the reading timer alive exactly while something needs reading.
    fn update_pump(&self) {
        let needed = {
            let inner = self.inner.borrow();
            inner.agent.ids().iter().any(|id| {
                inner
                    .agent
                    .session(id)
                    .is_some_and(|session| session.state().is_running() && !session.is_attached())
            })
        };

        let present = self.inner.borrow().pump.is_some();

        if needed && !present {
            let server = self.clone();
            let source = glib::timeout_add_local(PUMP_INTERVAL, move || {
                server.inner.borrow_mut().agent.pump_detached();
                glib::ControlFlow::Continue
            });
            self.inner.borrow_mut().pump = Some(source);
        } else if !needed && present {
            if let Some(source) = self.inner.borrow_mut().pump.take() {
                source.remove();
            }
        }
    }

    // -- sending ------------------------------------------------------------

    fn send(&self, link: &Rc<RefCell<Link>>, event: &Event, descriptor: Option<BorrowedFd<'_>>) {
        let frame = match terminalko_proto::encode(event) {
            Ok(frame) => frame,
            Err(error) => {
                glib::g_warning!("terminalko-agent", "could not encode an event: {error}");
                return;
            }
        };

        let result = {
            let borrowed = link.borrow();
            write_all(borrowed.fd(), &frame, descriptor)
        };

        if let Err(error) = result {
            glib::g_debug!("terminalko-agent", "writing to a window failed: {error}");
            link.borrow_mut().alive = false;
        }
    }

    fn broadcast(&self, event: &Event) {
        let links: Vec<Rc<RefCell<Link>>> = self.inner.borrow().links.clone();
        for link in &links {
            if link.borrow().alive {
                self.send(link, event, None);
            }
        }
        self.forget_dead_links();
    }

    fn broadcast_state(&self, id: &str) {
        let state = self
            .inner
            .borrow()
            .agent
            .session(id)
            .map_or(State::Stopped, |session| session.state().clone());

        self.broadcast(&Event::StateChanged {
            id: id.to_owned(),
            state,
        });
    }

    fn forget_dead_links(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.links.retain(|link| link.borrow().alive);

        if inner.links.is_empty() && inner.idle_since.is_none() {
            inner.idle_since = Some(Instant::now());
        }
    }

    // -- idleness -----------------------------------------------------------

    /// Ends the agent once it has no windows and no sessions for long enough.
    ///
    /// A single running session keeps it alive, which is what lets a window
    /// close without taking the work with it.
    fn watch_for_idleness(&self) {
        let server = self.clone();

        glib::timeout_add_local(IDLE_CHECK, move || {
            let quit = {
                let mut inner = server.inner.borrow_mut();

                let busy = !inner.links.is_empty() || inner.agent.has_running_sessions();
                if busy {
                    inner.idle_since = None;
                    false
                } else {
                    let since = *inner.idle_since.get_or_insert_with(Instant::now);
                    since.elapsed() >= inner.idle_timeout
                }
            };

            if quit {
                glib::g_message!("terminalko-agent", "nothing left to do, exiting");
                if let Some(main_loop) = server.inner.borrow().main_loop.clone() {
                    main_loop.quit();
                }
                return glib::ControlFlow::Break;
            }

            glib::ControlFlow::Continue
        });
    }

    /// Reports what each session is running, whenever that changes.
    fn watch_foreground_jobs(&self) {
        let server = self.clone();

        glib::timeout_add_local(FOREGROUND_CHECK, move || {
            let changes = {
                let mut inner = server.inner.borrow_mut();
                let ids = inner.agent.ids();
                let mut changes = Vec::new();

                for id in ids {
                    let Some(session) = inner.agent.session(&id) else {
                        continue;
                    };
                    if !session.state().is_running() {
                        continue;
                    }

                    let Some(job) = session.foreground() else {
                        continue;
                    };
                    let seen = (job.title(), job.is_root);

                    if inner.foreground.get(&id) != Some(&seen) {
                        inner.foreground.insert(id.clone(), seen.clone());
                        changes.push((id, seen));
                    }
                }

                // Sessions that have gone are forgotten, or a restarted session
                // would inherit a stale label.
                let live: HashSet<String> = inner.agent.ids().into_iter().collect();
                inner.foreground.retain(|id, _| live.contains(id));

                changes
            };

            for (id, (program, is_root)) in changes {
                server.broadcast(&Event::Running {
                    id,
                    program,
                    is_root,
                });
            }

            glib::ControlFlow::Continue
        });
    }

    /// Removes the socket, so the next agent is not blocked by a stale one.
    pub fn cleanup(&self) {
        let path = paths::socket_path();
        if let Err(error) = std::fs::remove_file(&path) {
            if error.kind() != io::ErrorKind::NotFound {
                glib::g_debug!(
                    "terminalko-agent",
                    "could not remove {}: {error}",
                    path.display()
                );
            }
        }
    }
}

/// Whether a container is running, as its runtime reports it.
fn container_is_running(runtime: terminalko_config::ContainerRuntime, name: &str) -> bool {
    crate::discover::treat_as_running(&crate::discover::containers_for(runtime), name)
}

/// Turns a wait status into the code a window should see. A signalled child
/// reports `128 + signal`, as shells do.
#[must_use]
pub fn exit_code(status: i32) -> i32 {
    if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_exit_reports_its_code() {
        // Wait statuses are encoded: the low byte is the signal, the next is the
        // exit code.
        assert_eq!(exit_code(0), 0);
        assert_eq!(exit_code(3 << 8), 3);
    }

    #[test]
    fn a_signalled_child_reports_the_shell_convention() {
        assert_eq!(exit_code(libc::SIGTERM), 128 + libc::SIGTERM);
    }
}
