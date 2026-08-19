//! What VTE tolerates when a terminal's pty changes.
//!
//! Run by hand, with a display:
//!
//! ```sh
//! cargo run -p terminalko --example pty_detach
//! ```
//!
//! On VTE 0.84.1 the last step crashes: `vte_terminal_set_pty(terminal, NULL)`
//! segfaults even for a plain owned pty with no child. Terminalko therefore
//! never detaches a pty that way — see `docs/spec/session-agent.md`.

use adw::prelude::*;
use vte4::prelude::*;

fn pty() -> vte4::Pty {
    vte4::Pty::new_sync(vte4::PtyFlags::DEFAULT, None::<&gtk::gio::Cancellable>)
        .expect("a pty can be created")
}

fn main() {
    let app = adw::Application::builder()
        .application_id("me.dusansimic.terminalko.PtyDetachProbe")
        .build();

    app.connect_activate(|app| {
        let window = adw::ApplicationWindow::builder().application(app).build();
        let terminal = vte4::Terminal::new();
        window.set_content(Some(&terminal));

        let first = pty();
        terminal.set_pty(Some(&first));
        println!(
            "1. installed a pty:            {}",
            terminal.pty().is_some()
        );

        let second = pty();
        terminal.set_pty(Some(&second));
        println!(
            "2. replaced it with another:   {}",
            terminal.pty().is_some()
        );

        println!("3. clearing it with None (expected to crash on VTE 0.84)…");
        terminal.set_pty(None::<&vte4::Pty>);
        println!(
            "   survived, pty is now:       {:?}",
            terminal.pty().is_some()
        );

        app.quit();
    });

    app.run();
}
