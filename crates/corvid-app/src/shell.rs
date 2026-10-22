//! The browser window: our sidebar UI (an HTML page) next to a content area
//! that holds one Chromium view per tab. Only the active tab's view is visible.
//!
//! The sidebar sends commands by logging `\u{1}corvid:{json}` to its console,
//! which we receive in `on_console_message`. We answer by running JavaScript
//! in the sidebar (`window.corvid.render(...)`). This is a prototype bridge;
//! the plan is to replace it with CEF's message router (see docs/ARCHITECTURE.md).
//!
//! Everything here runs on CEF's UI thread, so state lives in a thread-local.
//! CEF calls can synchronously trigger our callbacks, so we never call into
//! CEF while the state is borrowed: copy the handles out, release, then call.

use cef::*;
use corvid_core::{
    input::{self, HOME_URL},
    tabs::{Tab, TabId, TabStrip},
};
use serde::Deserialize;
use std::{cell::RefCell, collections::HashMap, os::raw::c_int};

/// Window and sidebar background, as ARGB.
pub const WINDOW_BACKGROUND: u32 = 0xFF_1C_1B_22;
const PAGE_BACKGROUND: u32 = 0xFF_FF_FF_FF;
const SIDEBAR_WIDTH: i32 = 264;
const SIDEBAR_HTML: &str = include_str!("../ui/sidebar.html");
const BRIDGE_PREFIX: &str = "\u{1}corvid:";

/// Keyboard shortcut ids passed to `Window::set_accelerator`.
mod command {
    pub const NEW_TAB: i32 = 1;
    pub const CLOSE_TAB: i32 = 2;
    pub const FOCUS_ADDRESS: i32 = 3;
    pub const RELOAD: i32 = 4;
    pub const TOGGLE_SIDEBAR: i32 = 5;
}

/// Windows virtual-key codes, which Chromium uses on every platform.
mod key {
    pub const L: i32 = 0x4C;
    pub const R: i32 = 0x52;
    pub const S: i32 = 0x53;
    pub const T: i32 = 0x54;
    pub const W: i32 = 0x57;
}

#[derive(Default)]
struct Shell {
    window: Option<Window>,
    sidebar: Option<BrowserView>,
    content: Option<Panel>,
    strip: TabStrip,
    views: HashMap<TabId, BrowserView>,
    sidebar_ready: bool,
    sidebar_hidden: bool,
}

thread_local! {
    static SHELL: RefCell<Shell> = RefCell::new(Shell::default());
}

fn with_shell<R>(f: impl FnOnce(&mut Shell) -> R) -> R {
    SHELL.with_borrow_mut(f)
}

/// Creates the window. Called once Chromium has started.
pub fn open_window() {
    let Some(content) = panel_create(None) else {
        eprintln!("corvid: could not create the content area");
        return;
    };
    content.set_to_fill_layout();
    content.set_background_color(WINDOW_BACKGROUND);

    let sidebar_url = data_uri(SIDEBAR_HTML, "text/html");
    let Some(sidebar) = create_browser_view(Role::Sidebar, &sidebar_url, WINDOW_BACKGROUND) else {
        eprintln!("corvid: could not create the sidebar");
        return;
    };

    with_shell(|shell| {
        shell.sidebar = Some(sidebar.clone());
        shell.content = Some(content.clone());
    });
    let mut delegate = CorvidWindow::new(sidebar, content);
    window_create_top_level(Some(&mut delegate));
}

// ---------------------------------------------------------------------------
// Tab operations

fn open_tab(url: &str, activate: bool) {
    let id = with_shell(|shell| shell.strip.open(url, activate));
    let Some(view) = create_browser_view(Role::Tab, url, PAGE_BACKGROUND) else {
        with_shell(|shell| shell.strip.close(id));
        return;
    };
    view.set_visible(0);
    let content = with_shell(|shell| {
        shell.views.insert(id, view.clone());
        shell.content.clone()
    });
    if let Some(content) = content {
        content.add_child_view(Some(&mut View::from(&view)));
    }
    show_active_tab();
    push_state();
}

fn close_tab(id: TabId) {
    let (view, content, none_left) = with_shell(|shell| {
        shell.strip.close(id);
        (shell.views.remove(&id), shell.content.clone(), shell.strip.tabs().is_empty())
    });
    if let Some(view) = view {
        if let Some(host) = view.browser().and_then(|browser| browser.host()) {
            host.close_browser(1);
        }
        if let Some(content) = content {
            content.remove_child_view(Some(&mut View::from(&view)));
        }
    }
    if none_left {
        open_tab(HOME_URL, true);
    } else {
        show_active_tab();
        push_state();
    }
}

fn activate_tab(id: TabId) {
    if with_shell(|shell| shell.strip.activate(id)) {
        show_active_tab();
        push_state();
    }
}

/// Makes the active tab's view the only visible one and gives it focus.
fn show_active_tab() {
    let (active, views, content) = with_shell(|shell| {
        let views: Vec<_> = shell.views.iter().map(|(id, view)| (*id, view.clone())).collect();
        (shell.strip.active(), views, shell.content.clone())
    });
    for (id, view) in &views {
        view.set_visible(c_int::from(Some(*id) == active));
    }
    if let Some(content) = content {
        content.layout();
    }
    if let Some((_, view)) = views.iter().find(|(id, _)| Some(*id) == active) {
        view.request_focus();
    }
}

fn active_browser() -> Option<Browser> {
    let view = with_shell(|shell| {
        let active = shell.strip.active()?;
        shell.views.get(&active).cloned()
    })?;
    view.browser()
}

fn navigate_active(url: &str) {
    match active_browser().and_then(|browser| browser.main_frame()) {
        Some(frame) => frame.load_url(Some(&CefString::from(url))),
        None => open_tab(url, true),
    }
}

fn toggle_sidebar() {
    let (sidebar, window, hidden) = with_shell(|shell| {
        shell.sidebar_hidden = !shell.sidebar_hidden;
        (shell.sidebar.clone(), shell.window.clone(), shell.sidebar_hidden)
    });
    if let Some(sidebar) = sidebar {
        sidebar.set_visible(c_int::from(!hidden));
    }
    if let Some(window) = window {
        window.layout();
    }
    if hidden {
        show_active_tab();
    }
}

/// Focuses the sidebar's address box. With `new_tab`, Enter opens a new tab.
fn focus_address(new_tab: bool) {
    if with_shell(|shell| shell.sidebar_hidden) {
        toggle_sidebar();
    }
    let sidebar = with_shell(|shell| shell.sidebar.clone());
    if let Some(sidebar) = &sidebar {
        sidebar.request_focus();
    }
    run_in_sidebar(sidebar, &format!("window.corvid?.focusAddress({new_tab})"));
}

fn run_command(id: c_int) -> bool {
    match id {
        command::NEW_TAB => focus_address(true),
        command::FOCUS_ADDRESS => focus_address(false),
        command::CLOSE_TAB => {
            if let Some(active) = with_shell(|shell| shell.strip.active()) {
                close_tab(active);
            }
        }
        command::RELOAD => {
            if let Some(browser) = active_browser() {
                browser.reload();
            }
        }
        command::TOGGLE_SIDEBAR => toggle_sidebar(),
        _ => return false,
    }
    true
}

// ---------------------------------------------------------------------------
// Sidebar bridge

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
enum SidebarMessage {
    Ready,
    Navigate { input: String },
    NewTab { input: String },
    Activate { id: TabId },
    Close { id: TabId },
    Back,
    Forward,
    Reload,
}

fn on_sidebar_message(payload: &str) {
    let message = match serde_json::from_str::<SidebarMessage>(payload) {
        Ok(message) => message,
        Err(err) => {
            eprintln!("corvid: ignoring sidebar message {payload:?}: {err}");
            return;
        }
    };
    match message {
        SidebarMessage::Ready => {
            with_shell(|shell| shell.sidebar_ready = true);
            push_state();
        }
        SidebarMessage::Navigate { input } => navigate_active(&input::to_url(&input)),
        SidebarMessage::NewTab { input } => open_tab(&input::to_url(&input), true),
        SidebarMessage::Activate { id } => activate_tab(id),
        SidebarMessage::Close { id } => close_tab(id),
        SidebarMessage::Back => active_browser().iter().for_each(|browser| browser.go_back()),
        SidebarMessage::Forward => active_browser().iter().for_each(|browser| browser.go_forward()),
        SidebarMessage::Reload => active_browser().iter().for_each(|browser| browser.reload()),
    }
}

/// Sends the tab list to the sidebar.
fn push_state() {
    let (json, sidebar, ready) = with_shell(|shell| {
        let json = serde_json::to_string(&shell.strip.snapshot()).unwrap_or_default();
        (json, shell.sidebar.clone(), shell.sidebar_ready)
    });
    if ready {
        run_in_sidebar(sidebar, &format!("window.corvid?.render({json})"));
    }
}

fn run_in_sidebar(sidebar: Option<BrowserView>, code: &str) {
    let frame = sidebar
        .and_then(|view| view.browser())
        .and_then(|browser| browser.main_frame());
    if let Some(frame) = frame {
        frame.execute_java_script(
            Some(&CefString::from(code)),
            Some(&CefString::from("corvid://sidebar")),
            0,
        );
    }
}

// ---------------------------------------------------------------------------
// Chromium callbacks

/// Which part of the window a Chromium view belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Sidebar,
    Tab,
}

fn create_browser_view(role: Role, url: &str, background: u32) -> Option<BrowserView> {
    let mut client = CorvidClient::new(role);
    let settings = BrowserSettings {
        background_color: background,
        ..Default::default()
    };
    let url = CefString::from(url);
    match role {
        Role::Sidebar => {
            let mut delegate = SidebarView::new();
            browser_view_create(Some(&mut client), Some(&url), Some(&settings), None, None, Some(&mut delegate))
        }
        Role::Tab => {
            let mut delegate = TabView::new();
            browser_view_create(Some(&mut client), Some(&url), Some(&settings), None, None, Some(&mut delegate))
        }
    }
}

/// The tab whose view is showing `browser`.
fn tab_for(browser: &Browser) -> Option<TabId> {
    let views: Vec<_> = with_shell(|shell| shell.views.iter().map(|(id, view)| (*id, view.clone())).collect());
    views.into_iter().find_map(|(id, view)| {
        let mut other = view.browser()?;
        (browser.is_same(Some(&mut other)) != 0).then_some(id)
    })
}

fn update_tab(browser: &Browser, update: impl FnOnce(&mut Tab)) {
    let Some(id) = tab_for(browser) else { return };
    with_shell(|shell| shell.strip.get_mut(id).map(update));
    push_state();
}

/// Runs work on the UI thread after the current callback returns. Used for
/// anything that creates or destroys browsers from inside a CEF callback.
fn post(task: Deferred) {
    let mut task = DeferredTask::new(RefCell::new(Some(task)));
    post_task(ThreadId::UI, Some(&mut task));
}

enum Deferred {
    OpenTab { url: String, activate: bool },
    SidebarMessage(String),
}

wrap_task! {
    struct DeferredTask {
        work: RefCell<Option<Deferred>>,
    }

    impl Task {
        fn execute(&self) {
            match self.work.borrow_mut().take() {
                Some(Deferred::OpenTab { url, activate }) => open_tab(&url, activate),
                Some(Deferred::SidebarMessage(payload)) => on_sidebar_message(&payload),
                None => {}
            }
        }
    }
}

wrap_client! {
    struct CorvidClient {
        role: Role,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(CorvidDisplay::new(self.role))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(CorvidLifeSpan::new())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            (self.role == Role::Tab).then(CorvidLoad::new)
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            (self.role == Role::Sidebar).then(SidebarRequests::new)
        }
    }
}

wrap_display_handler! {
    struct CorvidDisplay {
        role: Role,
    }

    impl DisplayHandler {
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if self.role != Role::Tab {
                return;
            }
            if let (Some(browser), Some(title)) = (browser, title) {
                let title = title.to_string();
                update_tab(browser, |tab| tab.title = title);
            }
        }

        fn on_address_change(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if self.role != Role::Tab || frame.is_some_and(|frame| frame.is_main() == 0) {
                return;
            }
            if let (Some(browser), Some(url)) = (browser, url) {
                let url = url.to_string();
                update_tab(browser, |tab| tab.url = url);
            }
        }

        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            _level: LogSeverity,
            message: Option<&CefString>,
            _source: Option<&CefString>,
            _line: c_int,
        ) -> c_int {
            if self.role != Role::Sidebar {
                return 0;
            }
            let Some(message) = message.map(CefString::to_string) else { return 0 };
            match message.strip_prefix(BRIDGE_PREFIX) {
                Some(payload) => {
                    post(Deferred::SidebarMessage(payload.to_string()));
                    1
                }
                None => 0,
            }
        }
    }
}

wrap_load_handler! {
    struct CorvidLoad;

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            browser: Option<&mut Browser>,
            is_loading: c_int,
            _can_go_back: c_int,
            _can_go_forward: c_int,
        ) {
            if let Some(browser) = browser {
                update_tab(browser, |tab| tab.loading = is_loading != 0);
            }
        }
    }
}

wrap_life_span_handler! {
    struct CorvidLifeSpan;

    impl LifeSpanHandler {
        /// Pages asking for a new window (target=_blank, window.open, middle
        /// click) get a new tab instead.
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut c_int>,
        ) -> c_int {
            let url = target_url.map(CefString::to_string).unwrap_or_default();
            if !url.is_empty() {
                let activate = target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB;
                post(Deferred::OpenTab { url, activate });
            }
            1
        }
    }
}

wrap_request_handler! {
    struct SidebarRequests;

    impl RequestHandler {
        /// The sidebar only ever shows our own page. Links clicked in it open as tabs.
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: c_int,
            _is_redirect: c_int,
        ) -> c_int {
            let url = request.map(|request| CefString::from(&request.url()).to_string()).unwrap_or_default();
            if url.starts_with("data:") {
                return 0;
            }
            post(Deferred::OpenTab { url, activate: true });
            1
        }
    }
}

wrap_browser_view_delegate! {
    struct SidebarView;

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: SIDEBAR_WIDTH, height: 600 }
        }

        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: SIDEBAR_WIDTH, height: 200 }
        }
    }

    impl BrowserViewDelegate {}
}

wrap_browser_view_delegate! {
    struct TabView;

    impl ViewDelegate {}

    impl BrowserViewDelegate {}
}

wrap_window_delegate! {
    struct CorvidWindow {
        sidebar: BrowserView,
        content: Panel,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1280, height: 840 }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else { return };

            let layout = window.set_to_box_layout(Some(&BoxLayoutSettings {
                horizontal: 1,
                cross_axis_alignment: AxisAlignment::STRETCH,
                ..Default::default()
            }));
            let mut sidebar = View::from(&self.sidebar);
            let mut content = View::from(&self.content);
            window.add_child_view(Some(&mut sidebar));
            window.add_child_view(Some(&mut content));
            if let Some(layout) = layout {
                layout.set_flex_for_view(Some(&mut content), 1);
            }

            window.set_background_color(WINDOW_BACKGROUND);
            window.set_title(Some(&CefString::from("Corvid")));
            window.set_accelerator(command::NEW_TAB, key::T, 0, 1, 0);
            window.set_accelerator(command::CLOSE_TAB, key::W, 0, 1, 0);
            window.set_accelerator(command::FOCUS_ADDRESS, key::L, 0, 1, 0);
            window.set_accelerator(command::RELOAD, key::R, 0, 1, 0);
            window.set_accelerator(command::TOGGLE_SIDEBAR, key::S, 0, 1, 0);
            window.show();

            with_shell(|shell| shell.window = Some(window.clone()));
            open_tab(HOME_URL, true);
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            let old = with_shell(std::mem::take);
            drop(old);
            quit_message_loop();
        }

        /// Lets every page run its "leave this page?" handler before closing.
        fn can_close(&self, _window: Option<&mut Window>) -> c_int {
            let views: Vec<BrowserView> = with_shell(|shell| {
                shell.views.values().cloned().chain(shell.sidebar.clone()).collect()
            });
            let mut all_closed = 1;
            for view in views {
                if let Some(host) = view.browser().and_then(|browser| browser.host()) {
                    if host.try_close_browser() == 0 {
                        all_closed = 0;
                    }
                }
            }
            all_closed
        }

        fn on_accelerator(&self, _window: Option<&mut Window>, command_id: c_int) -> c_int {
            c_int::from(run_command(command_id))
        }
    }
}

fn data_uri(body: &str, mime: &str) -> String {
    let base64 = CefString::from(&base64_encode(Some(body.as_bytes())));
    let encoded = CefString::from(&uriencode(Some(&base64), 0)).to_string();
    format!("data:{mime};base64,{encoded}")
}
