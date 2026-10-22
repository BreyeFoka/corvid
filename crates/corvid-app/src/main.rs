//! Corvid: an open-source AI browser for Linux, built on Chromium (via CEF).
//!
//! Chromium runs this same executable for its helper processes (renderers,
//! GPU, network). `execute_process` handles those and returns early; only the
//! main "browser" process goes on to open a window.

mod shell;

use cef::*;
use std::path::PathBuf;

fn main() {
    let args = args::Args::new();
    let Some(cmd_line) = args.as_cmd_line() else {
        eprintln!("corvid: could not read the command line");
        std::process::exit(1);
    };

    // Tell libcef which API version these bindings were generated for.
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);

    let is_browser_process = cmd_line.has_switch(Some(&CefString::from("type"))) == 0;
    let mut app = CorvidApp::new();
    let exit_code = execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    if !is_browser_process {
        std::process::exit(exit_code);
    }

    let profile = profile_dir();
    if let Err(err) = std::fs::create_dir_all(&profile) {
        eprintln!("corvid: cannot create profile folder {}: {err}", profile.display());
        std::process::exit(1);
    }

    let settings = Settings {
        // See docs/ARCHITECTURE.md ("Sandbox") before shipping.
        no_sandbox: 1,
        root_cache_path: CefString::from(profile.to_string_lossy().as_ref()),
        cache_path: CefString::from(profile.join("Default").to_string_lossy().as_ref()),
        persist_session_cookies: 1,
        background_color: shell::WINDOW_BACKGROUND,
        ..Default::default()
    };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut()) != 1 {
        eprintln!("corvid: Chromium failed to start");
        std::process::exit(1);
    }

    run_message_loop();
    shutdown();
}

/// `$XDG_DATA_HOME/corvid`, usually `~/.local/share/corvid`.
fn profile_dir() -> PathBuf {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    data_home.join("corvid")
}

wrap_app! {
    struct CorvidApp;

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let is_browser_process = process_type.is_none_or(|kind| kind.to_string().is_empty());
            let Some(command_line) = command_line else { return };
            if !is_browser_process {
                return;
            }
            // Run natively on Wayland when there is a Wayland session, X11 otherwise.
            // Passing --ozone-platform=x11 on the command line still wins.
            let has = |name: &str| command_line.has_switch(Some(&CefString::from(name))) != 0;
            if !has("ozone-platform") && !has("ozone-platform-hint") {
                command_line.append_switch_with_value(
                    Some(&CefString::from("ozone-platform-hint")),
                    Some(&CefString::from("auto")),
                );
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(CorvidBrowserProcess::new())
        }
    }
}

wrap_browser_process_handler! {
    struct CorvidBrowserProcess;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            shell::open_window();
        }
    }
}
