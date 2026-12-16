# Corvid

A web browser for Linux, written in Rust on top of Chromium (through the Chromium Embedded Framework). The goal is an open-source browser with an AI assistant built in. It's early: today it's the browser shell, and the AI part isn't written yet.

## What works

- Tabs in a sidebar on the left, with the page on the right. Each tab is its own Chromium view, and only the active one is shown.
- An address box that takes a full URL, a bare host like `github.com/foo` (it adds `https://`, or `http://` for local addresses), or anything else as a DuckDuckGo search.
- Back, forward, reload and close from the sidebar.
- Links that would open a new window open a new tab instead.
- Keyboard shortcuts:

| Keys | Action |
| --- | --- |
| Ctrl+T | New tab |
| Ctrl+W | Close tab |
| Ctrl+L | Go to the address box |
| Ctrl+R | Reload |
| Ctrl+S | Show or hide the sidebar |

## How it's built

Two crates:

- `corvid-core` holds the browser logic with no Chromium in it (the tab list, turning typed text into a URL), so it can be unit tested on its own.
- `corvid-app` is the window. The sidebar is an HTML page, and Chromium runs the same executable again for its helper processes (renderer, GPU, network).

The sidebar talks to Rust through console messages for now. That's a stopgap, to be replaced by CEF's message router. The Chromium sandbox is also off for now, so don't use Corvid for anything sensitive yet.

## Building

Needs Rust (2024 edition) and `ninja` (`sudo apt install ninja-build`). The first build downloads the Chromium binaries, which takes a while.

```bash
scripts/dev.sh          # build and run
scripts/dev.sh build    # build only
scripts/dev.sh run      # run the last build
cargo test -p corvid-core
```

Profile data goes to `~/.local/share/corvid`.

## License

MPL-2.0, as set in `Cargo.toml`.
