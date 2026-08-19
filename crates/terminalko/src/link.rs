//! The window's end of the connection to the session agent.
//!
//! Events arrive on the GLib main loop: the socket is watched through a
//! `gio::Socket`, and each readable turn drains whatever whole messages have
//! arrived. Descriptors cannot travel through GObject signals, so events are
//! delivered to one closure rather than emitted.

use std::cell::RefCell;
use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::{gio, glib};
use terminalko_agent::client::Client;
use terminalko_agent::paths;
use terminalko_proto::{Event, PROTOCOL_VERSION, Request};

/// What to do with each event from the agent.
type Handler = Box<dyn Fn(Event, Option<OwnedFd>) + 'static>;

/// A live connection to the agent.
#[derive(Clone)]
pub struct AgentLink {
    inner: Rc<Inner>,
}

struct Inner {
    client: RefCell<Client>,
    handler: RefCell<Option<Handler>>,
}

impl std::fmt::Debug for AgentLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The event handler is a closure and cannot be described.
        formatter
            .debug_struct("AgentLink")
            .field("client", &self.inner.client)
            .finish_non_exhaustive()
    }
}

impl AgentLink {
    /// Connects, starting an agent if none is running.
    ///
    /// # Errors
    ///
    /// If no agent can be reached or started.
    pub fn connect() -> io::Result<Self> {
        let program = agent_program()?;
        let client = Client::connect_or_start(&program)?;

        let link = Self {
            inner: Rc::new(Inner {
                client: RefCell::new(client),
                handler: RefCell::new(None),
            }),
        };

        link.watch()?;
        link.send(&Request::Hello {
            version: PROTOCOL_VERSION,
            pid: rustix::process::getpid().as_raw_nonzero().get(),
        })?;

        Ok(link)
    }

    /// Installs the handler every event goes to. Replaces any previous one.
    pub fn on_event(&self, handler: impl Fn(Event, Option<OwnedFd>) + 'static) {
        *self.inner.handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Sends a request.
    ///
    /// # Errors
    ///
    /// If the connection has failed.
    pub fn send(&self, request: &Request) -> io::Result<()> {
        self.inner.client.borrow_mut().send(request)
    }

    /// Watches the socket on the main loop.
    fn watch(&self) -> io::Result<()> {
        // gio::Socket owns what it is given, so it gets a duplicate; the client
        // keeps reading and writing through its own descriptor.
        let duplicate = self
            .inner
            .client
            .borrow()
            .as_fd()
            .try_clone_to_owned()
            .map_err(io::Error::other)?;

        let socket =
            gio::Socket::from_fd(duplicate).map_err(|error| io::Error::other(error.to_string()))?;

        let link = self.clone();
        let source = gio::prelude::SocketExtManual::create_source(
            &socket,
            glib::IOCondition::IN | glib::IOCondition::HUP,
            None::<&gio::Cancellable>,
            Some("terminalko agent link"),
            glib::Priority::DEFAULT,
            // The source holds the socket, and so the duplicated descriptor,
            // for as long as it is attached.
            move |socket: &gio::Socket, _| {
                let _keep_alive = socket;
                if link.drain() {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            },
        );

        source.attach(Some(&glib::MainContext::default()));

        Ok(())
    }

    /// Reads every whole message that has arrived. Returns whether the
    /// connection is still usable.
    fn drain(&self) -> bool {
        loop {
            let next = self.inner.client.borrow_mut().poll_event();

            match next {
                Ok(Some((event, descriptor))) => {
                    // The handler is called with no borrow held: it will send
                    // requests of its own.
                    let handler = self.inner.handler.borrow();
                    if let Some(handler) = handler.as_ref() {
                        handler(event, descriptor);
                    }
                }
                Ok(None) => return true,
                Err(error) => {
                    glib::g_warning!("terminalko", "the agent connection failed: {error}");
                    return false;
                }
            }
        }
    }
}

/// Where the agent executable is.
///
/// `TK_AGENT_PATH` wins, for development and for tests. Otherwise it is looked
/// for beside this executable, which is true both in a cargo target directory
/// and in an installed prefix, and finally left to `PATH`.
fn agent_program() -> io::Result<PathBuf> {
    const PROGRAM: &str = "terminalko-agent";

    if let Some(path) = std::env::var_os("TK_AGENT_PATH") {
        return Ok(PathBuf::from(path));
    }

    if let Ok(current) = std::env::current_exe() {
        if let Some(sibling) = current.parent().map(|dir| dir.join(PROGRAM)) {
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
    }

    Ok(PathBuf::from(PROGRAM))
}

/// Where the agent listens, for messages that mention it.
#[must_use]
pub fn socket_description() -> String {
    paths::socket_path().display().to_string()
}
