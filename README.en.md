<div align="center">

<h1><img src="assets/icon/64.svg" width="64" height="64" alt="Icon of a cat peeking out of a gap in the screen"><br>Skimado</h1>

**A dock for your second monitor that never takes focus**

A free app for Windows 11 that keeps the time, volume, current track, events, and more along the edge of a second monitor.

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/hero-still.webp">
  <img src="docs/images/hero.webp" width="100%" alt="While text is typed on the upper screen, a finger swipes Skimado on the lower monitor, and opens and closes the dashboard. The typing is never interrupted">
</picture>

<sub>The lower monitor shows the real app. The upper screen is an illustration. The pictures on this page show the Japanese interface.</sub>

[日本語](README.md) · English · [简体中文](README.zh-CN.md)

</div>

> [!NOTE]
> There is no installer yet. Skimado will be available on the Microsoft Store. For now, you can [build it from source](#getting-started).

[What it does](#what-it-does) · [Getting started](#getting-started) · [Privacy](#privacy) · [Known limits](#known-limits)

## Why I made it

You may keep music or a chat open on your second monitor, but usually you only want a glance. Yet each time you touch it, another window comes to the front, and you have to find your way back to your work.

Skimado puts a thin dock along the edge of the second monitor, with only the buttons you use often and the things you want to check. When you touch it, the window you are working in stays in front.

- **It does not take focus.** You can press and swipe it, and keep typing. Only buttons that open something, such as an app, bring what they open to the front. When a game or a video is full screen on the same monitor, the dock moves behind it.
- **It does not overlap maximized windows.** The dock reserves its own strip of the screen, so maximized windows stop at its edge. When it quits, the space is given back. I have tested many times on a real PC that this also happens after a forced stop or a crash.
- **It uses about 20 MB of memory.** It is written in Rust with [GPUI](https://gpui.rs/) and does not use a web view. The screen is drawn again only when something changes. See [How light it is](#how-light-it-is) for how this was measured.

## What it does

### Dock

<img src="docs/images/pages.webp" width="100%" alt="Three pages of the dock: app buttons with the current track, volume, and clock; AI agents with usage and events; and a calendar with PC resources and a timer">

The dock can have several pages, and you swipe left or right to switch. The picture above shows 3 pages stacked. There are 13 kinds of tiles, and you choose their size, position, and number.

<details>
<summary><b>All tiles</b></summary>

<br>

| Tile | Shows | When you touch it |
| --- | --- | --- |
| **Button** | An icon and a name | Opens an app, file, or web page, sends keys, or changes the page |
| **Now playing** | Album art, title, artist, and position (if the app provides it) | Previous, play or pause, next, and slide to change the position |
| **Volume** | The overall volume, and the volume of each app that is playing sound | Slide the bar to change it. Press the icon to mute |
| **Microphone** | Whether the microphone is on | Press to switch. While it is on, slide to change the volume |
| **Monitor brightness** | The brightness of each monitor (external monitors with DDC/CI. Some do not change while HDR is on) | Slide the bar to change it |
| **Clock** | Time, date, and seconds | Nothing |
| **Timer** | Time left | Press once to start |
| **Calendar** | This month, Japanese holidays, and marks on days with events | Nothing |
| **Events** | Coming events from Google Calendar | Nothing |
| **Picture** | A picture you like, or the pictures in a folder in turn. It can also be tiled like a pattern. Animated WebP, GIF, PNG, and SVG keep moving | With a folder, shows the next picture |
| **PC resources** | CPU, GPU, memory, VRAM, network, and drives | Nothing |
| **AI agents** | The status of running conversations (waiting, working, or done) | Opens the conversation, if it can be opened |
| **AI usage** | How much you have used, and when it resets | Nothing |

</details>

### Dashboard

<img src="docs/images/dashboard.webp" width="100%" alt="The dashboard in the Glass (dawn) theme, with a calendar, a timer, AI agents, usage, events, and resources. The dock stays at the bottom">

Swipe up from the dock to open the dashboard over the rest of the screen. The dock stays where it is, so your buttons do not move. Swipe down to close it, and your windows are there again at the same size.

### AI agents waiting for you

<p>
<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/agents-still.webp">
  <img src="docs/images/agents.webp" width="100%" alt="The AI agents tile. A conversation that was working starts to wait for a reply, gets a color, and moves to the top">
</picture>
</p>

Conversations running in Claude Code, Codex, [Orca](https://orca.dev/), and T3 Code are shown in one list. Those waiting for your reply get a color and move to the top. Press a row to open a conversation in Orca, T3 Code, or the Codex app.

### Ask an AI to arrange it

This is the dock before asking.

<img src="docs/images/ai-before.webp" width="100%" alt="A dock with app buttons, the current track, volume, and a clock">

After asking "Arrange it for work, with the AI agents and a timer first", it changed to this.

<img src="docs/images/ai-after.webp" width="100%" alt="A dock with AI agents, the current track, a timer, and a clock">

To use this, connect Claude Code or Codex. You can also ask for colors, such as "make it look like the sea at night". After a change, the dock shows "Undo".

<img src="docs/images/ai-undo.webp" width="400" alt="A notice that AI changed the layout, with a button to undo it">

The AI can change only the layout and the look. It cannot add buttons that run commands, send keys, or open web pages, and it cannot read the URLs of your calendars. This is off at first.

### Themes

<img src="docs/images/themes.webp" width="100%" alt="Four themes: Glass (night), Glass (dawn), Forest, and Sakura">

There are 15 themes. With Glass, your wallpaper shows through. With Soft, the tiles are raised with shadows. You can change the colors, corners, spacing, and font, and save the result under a name.

<details>
<summary><b>The other 11 themes</b></summary>

<br>

<img src="docs/images/themes-more.webp" width="100%" alt="The other themes: Soft (dark), Soft (light), Gray, Black, Navy, Sunset, Coffee, White, Mist, Paper, and Wisteria">

</details>

### Settings

<img src="docs/images/settings.webp" width="100%" alt="The Dock page of the settings window. With the Now playing tile chosen in the preview, its size and colors are shown below">

In the preview, drag over an empty area to add a tile, and drag tiles to move them. Drop a file, folder, or shortcut on the preview to make a button that opens it. Drop a picture on a picture tile to show it. Changes appear on the dock at once, so there is no save button. If you do not like a change, "Undo" takes you back one step at a time.

The settings are in one TOML file. You can also edit it in a text editor, and it applies as soon as you save.

## Getting started

### What you need

- Windows 11
- At least one monitor besides the main one (touch is convenient, but a mouse works too)
- [Rust](https://rustup.rs/) (the right version is installed when you build)
- "Desktop development with C++" in [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)

### Build and run

```powershell
git clone https://github.com/blackflame7983/skimado.git
cd skimado
cargo build --release
.\target\release\skimado.exe
```

The dock appears at the bottom of your second monitor. If you have a monitor with touch, it appears there.

To open the settings, use the cat icon in the notification area of the taskbar. To quit, choose "Quit" in the same place.

The interface follows the display language of Windows. You can also choose the language on the "General" page of the settings.

<details>
<summary><b>The settings file</b></summary>

<br>

The file is `%APPDATA%\Skimado\config.toml`. It is created when you first start Skimado, with a description of every item. If there is a mistake, the dock shows the line number and the reason, and keeps the last settings until you fix it.

</details>

<details>
<summary><b>Connect Claude Code or Codex</b></summary>

<br>

1. In the settings, open "Add-ons" and turn on "Changes from AI".
2. Press "Copy command", then paste it into a terminal and run it.
3. In a new conversation with the AI, ask something like "Arrange my dock for work".

Skimado runs as an [MCP](https://modelcontextprotocol.io/) server. "Undo" on the dock goes away after 15 seconds, but you can also undo from the settings within 24 hours.

</details>

<details>
<summary><b>Remove it</b></summary>

<br>

1. If you turned on starting with Windows, turn it off on the "General" page of the settings.
2. Choose "Quit" from the icon in the notification area.
3. If you connected an AI, remove it with `claude mcp remove skimado` or `codex mcp remove skimado`.
4. Delete the program, and the folders `%APPDATA%\Skimado` and `%LOCALAPPDATA%\Skimado`.

</details>

## Controls

These are for a dock at the bottom of the screen. You can also put it at the top, left, or right.

| To do this | Touch | Mouse |
| --- | --- | --- |
| Change the page | Swipe left or right | Drag left or right, or turn the wheel |
| Open or close the dashboard | Swipe up or down | Drag up or down |
| Change the volume or the position in a track | Slide along the bar | Drag the bar |
| Change the thickness of the dock | Hold the edge for 0.5 seconds, then drag | Drag the edge |

You can also open the dashboard with a button or a keyboard shortcut you choose. If you do not need swiping, you can turn it off in the settings.

## How light it is

| Item | Value |
| --- | --- |
| Memory | About 20 MB (private working set, close to "Memory" in Task Manager) |
| CPU | 2 to 3% of one core (0.2% or less of a CPU with 16 threads) |
| GPU memory | About 60 MB |
| Program | About 32 MB (add-ons are separate, 0.4 to 1.1 MB each) |

Measured in December 2026 on a dock in daily use, without touching it, on a PC that was also doing other work. Add-ons are separate programs, so they are not in this table. While conversations are running, the add-ons that read the status of AI agents use about 4% of one core on top of this.

The PC has Windows 11, a Ryzen 7 7800X3D, and 32 GB of memory. The screen is 1920×1200, with the Glass (night) theme.

## Add-ons

Features for one product only are in small programs of their own. They are all off at first, and those that are off do not start.

No add-on reads your sign-in information for any product. Only T3 Code uses its official command to make a read-only key, which expires in 1 hour.

<details>
<summary><b>All add-ons, and what they read</b></summary>

<br>

| Add-on | What it does | What it reads |
| --- | --- | --- |
| **Claude Code** | Shows the status of conversations | The output of the official command `claude agents`. For conversation files, only the time they changed |
| **Codex** | Shows the status of conversations, and usage | The output of the official command `codex app-server` |
| **Orca** | Shows the status of conversations, and the usage of each product | The output of the official command `orca` |
| **T3 Code** | Shows the status of conversations, and usage | The replies of T3 Code running on this PC |
| **Amazon Music** | Fills in the title and album art that are not given to Windows | Windows notifications, and the pictures used in them |

For what each one needs and reads in detail, see "Add-ons" in the settings.

</details>

## Privacy

Skimado does not collect anything about how you use it. It does not connect to show ads. See the [privacy policy](docs/privacy.en.md) for details.

| Data | Where it is kept |
| --- | --- |
| Settings | `%APPDATA%\Skimado\config.toml`, only on this PC |
| Calendar URLs | In the settings file, encrypted by Windows. Other PCs and other users cannot decrypt them |
| Events | Only in memory. They are not written to a file |
| Logs | `%LOCALAPPDATA%\Skimado\`. Track titles, event titles and places, and AI conversations are not written. The path or URL of something that could not be opened is written |

It connects to other computers only in these cases.

- **When you add a calendar, and after that.** It reads the events from the URL you added, every 15 minutes while the tile can be seen.
- **When you installed it from the Microsoft Store.** It asks the Microsoft Store whether there is an update, when it starts and every 6 hours.
- **When you turn on an add-on.** The Codex command, Orca, and T3 Code get usage from each company. Skimado only receives the result from them.
- **When you turn on "Changes from AI".** What is shown to the AI goes to the company of that AI: the layout of pages and tiles, tile settings, button names, themes, and the names of installed apps.

The Amazon Music add-on needs permission to read Windows notifications. This permission includes notifications from other apps, but they are used only to find the track. They are not stored or sent.

## Known limits

- The English and Chinese text was translated by AI. If something reads oddly, please tell me in [Issues](https://github.com/blackflame7983/skimado/issues).
- With only one monitor, the settings open instead of the dock. To show the dock, choose "Main monitor" for "Monitor".
- The calendar tile can show Japanese holidays only.
- Keys cannot be sent to apps running as administrator. Some games ignore the keys that are sent.
- If you swipe from the very edge of the screen, Windows opens Start or notifications first. Start a little further in.
- Google Calendar is read from its secret iCal URL. Changes can take several hours to arrive.
- Codex conversations are shown as "Working" even while they wait for your approval.
- Claude Code and Codex conversations started in a terminal or VS Code cannot be opened by pressing the row.
- I have tested it well only on a 14-inch touch monitor (1920×1200, 100% scaling). Other scaling, and PCs without a touch monitor, need more testing.

## Development

The documents for developers are in Japanese.

- [docs/architecture.md](docs/architecture.md): how it works, why, and measurements on a real PC
- [DESIGN.md](DESIGN.md): rules for spacing, colors, text, and motion
- [AGENTS.md](AGENTS.md): rules for development, and what each folder is for

After a change, run these 3 commands.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Name and icon

<img src="docs/images/icon.webp" width="100%" alt="The icon on 5 background colors. The cat takes the color of the background">

Skimado joins the Japanese words *sukima* (a gap) and *mado* (a window) with the English word *skim*.

In the icon, a cat peeks out of the gap between the screen and the dock. The cat is see-through, so it takes the color of your taskbar.

## License

[MIT License](LICENSE). The software it uses, and the licenses, are listed in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).

Skimado is made by one person, and is not connected with Microsoft, Google, Amazon, Anthropic, OpenAI, or any other company named here. Product names are trademarks of their owners. The app icons, tracks, events, and conversations in the pictures were made as samples.
