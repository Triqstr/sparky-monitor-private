# Ward's System Monitor

A small system monitor for the Linux desktop. It shows CPU use, memory and temperature in a little window you can put anywhere. On X11, it opens where you left it.

- **Live readings**, updated every 2 seconds. If no CPU temperature is found, it shows another sensor and names it, or N/A if there is none.
- **Tray icon:** click it to show or hide the monitor. The monitor has no button on the panel, unless your desktop has no tray (X11 only).
- **Processes window:** every running program, highest memory use first, with plain explanations. Click one to highlight it and its button. You can ask your own programs to close; it checks with you first and never forces them.
- **Find a browser tab:** in the Processes window, click an underlined PID. Your browser comes to the front with its own list of tabs and PIDs. Find the same PID there and double-click the tab to open it, so you can look before you close anything (X11 only).
- **History window:** line graphs of CPU, memory and temperature for the last 5 minutes. Right-click the monitor and choose History.
- **Settings:** colors, text size, and always on top (X11 only).
- **Updates:** right-click the monitor and choose Check for Updates.
- **Built-in help:** right-click the monitor and choose Help.

## Install

Download the `.deb` from the [Releases page](https://github.com/Triqstr/sparky-monitor/releases), then run:

    sudo apt install ./sparky-monitor_*_amd64.deb

## Update

From version 0.3.0 on, right-click the monitor and choose **Check for Updates**. If there is a newer version, the app downloads it from the Releases page and asks for your password to install it. It only checks when you ask it to. If you have an older version, install the new one by hand once, as above.

## Build from source

Install Rust from https://rustup.rs, then:

    sudo apt install build-essential pkg-config libgtk-4-dev
    cargo build --release
    ./target/release/sparky-monitor

Settings are kept in `~/.config/sparky-monitor/settings.conf`.

## Project status

Ward's System Monitor is in **alpha**. I use it once in a while, and nobody else has tried it yet. A version number starting with 0 means the app isn't finished, and things may still change.

**Be careful with "Safe To Kill".** It means the program is yours and isn't on the app's list of important ones. That list may miss something, and closing a program can lose unsaved work. Only close programs you recognize.

Goals before 1.0:

- Other people have used it on their own computers without serious problems.
- The list of protected programs has been checked on each major Linux desktop.

**Report bugs:** open an issue at https://github.com/Triqstr/sparky-monitor/issues. Give the version (right-click, then About), your desktop (such as XFCE), what you did and what happened.

## Support Ward's System Monitor

Ward's System Monitor is free. If it is useful to you, you can support it on [Ko-fi](https://ko-fi.com/futureflow). You can also right-click the monitor and choose **♥ Donate**.

## How this was made

I am not a programmer by background. The code was written with the help of AI assistants: Claude (by Anthropic), and possibly DeepSeek for the first version. I direct the design and test the app. Bug reports and code reviews are welcome.
