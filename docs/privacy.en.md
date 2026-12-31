# Skimado privacy policy

Last updated: December 31, 2026

Skimado is an app for Windows 11 made by kuro7983. This page explains what information Skimado uses and where it goes. It is a translation of the [Japanese version](privacy.md). If they differ, the Japanese version applies.

## In short

- Skimado sends nothing to the developer.
- If you installed it from the Microsoft Store, the developer can see usage and crash records that Microsoft collects. See "[Information from the Microsoft Store](#information-from-the-microsoft-store)".
- Skimado does not connect to other computers to record how you use it or to show ads. Only if you installed it from the Microsoft Store, it asks the Microsoft Store whether there is an update.
- You do not need an account.
- The information Skimado uses stays on your PC, and is used only to show things on the screen and to do what you ask.

## Information it uses

| Information | What it is for | Stored |
| --- | --- | --- |
| Settings, such as the layout of tiles, the apps and web pages that buttons open, the keys that buttons send, and colors | To show the dock and make the buttons work | In a file on your PC |
| Calendar URLs, if you add them | To read events | In the settings, encrypted by Windows (DPAPI) |
| Calendar names and colors, if you add them | To tell calendars apart in the settings, and to color events | In the settings, not encrypted |
| Titles, times, and places of events | To show them on the events and calendar tiles | No |
| Title, artist, and album art of the current track | To show them on the now playing tile | No |
| Names and volumes of apps that are playing sound | To show and change them on the volume tile | No |
| Whether the microphone is muted, and its volume. Skimado does not listen or record | To show and change them on the microphone tile | No |
| The brightness of monitors, and whether they use HDR | To show and change it on the monitor brightness tile | No |
| The list of installed apps, and their icons | To make buttons | Only those you choose, in the settings |
| The path of the picture or folder you choose, and the pictures in it, if you add a picture tile | To show them on the picture tile | Only the path, in the settings |
| Usage of the CPU, memory, and so on | To show it on the PC resources tile | No |
| The current image of the desktop. Besides the wallpaper, desktop icons may be in it | To show what is behind the tiles in the Glass themes | No |
| The position and kind of open windows, and which one is in front | To make room for full-screen apps, and to decide when to close the dashboard | No |
| Names of monitors | To choose the monitor for the dock, and to show them on the monitor brightness tile | In the settings, and in a record on your PC |

Skimado keeps a log of what it does on your PC. It is not sent to the developer. Besides the state of monitors and errors, it contains the following.

- The location of things a button could not open: the path of an app or file, or the URL of a web page
- Keys that could not be sent, and the path of apps and files whose icon could not be read
- The path of the settings file. It may contain your Windows user name
- Descriptions of mistakes in the settings. They may contain text from the settings, such as the name of a button
- The name or path of a theme file that could not be read. The path may contain your Windows user name
- The name of the player, when the track could not be read
- The number of events that were read. Calendars are written as numbers, not names

If you turn on a detailed log with the environment variable `RUST_LOG`, the following is also written. It is off at first. On a PC where `RUST_LOG` is set for other development tools, the detailed log of Skimado may also be on.

- The kind (class name) of the window that covers the screen
- The settings, such as the names of buttons, the paths of apps and files they open, the URLs of web pages, and the keys they send. Calendar names and URLs, and the paths of pictures, are hidden
- Keys pressed in the settings while you choose a keyboard shortcut or the keys a button sends
- The name of the app that is playing
- The position of fingers that touched the dock or the settings, and the names of monitors
- The path of files that changed in the same folder as the settings

Track titles, event titles and places, calendar URLs, the paths and names of pictures, and AI conversations are not written. A new log file is started when Skimado starts and when the file reaches 1 MB. Only the current file and the one before it are kept.

## When you turn on an add-on

All add-ons are off at first. Only those you turn on read the following. They use it only to show it on the screen, and do not store it.

| Add-on | What it reads |
| --- | --- |
| Amazon Music | Windows notifications, and the pictures Amazon Music stores for them. The permission to read notifications includes those of other apps. Skimado uses them only to find information about the track |
| Claude Code | The titles, folders, and status of conversations, from the official command. The time each conversation file changed (not what is in it). The names of running programs, to tell which app a conversation is in |
| Codex | The titles of conversations (or the first request, if there is none), folders, status, the name of the app where the conversation started, and usage, from the official command |
| Orca | The titles of conversations, workspace names, status, the last reply, and usage, from the official command. It receives the whole reply, and shows only the part that fits |
| T3 Code | The titles of conversations, project names, status, and usage, from T3 Code running on your PC. It makes a temporary read-only key |

To get usage, each product may ask its own service. The privacy policy of that product applies to this.

## When it connects to other computers

Skimado connects to other computers in the following 3 cases.

**When you use a calendar**, it connects to the provider of the URL (such as Google) to read events: when you add or check a URL in the settings, and when it reads the events again later. The provider receives what is needed to connect, such as your IP address.

**When you choose a location on a network**, it also connects to that PC or NAS to read icons and pictures.

**Updates** are checked only if you installed Skimado from the Microsoft Store: when it starts, every 6 hours after that, and when you open "About". The Microsoft Store in Windows makes the connection, and it connects to Microsoft. The check sends nothing to the developer. The Microsoft Store may also update Skimado automatically.

**When you turn on "Changes from AI" and connect Claude Code or Codex**, Skimado gives the following to that AI when it asks.

- The names and sizes of pages, and the kinds, layout, and sizes of tiles
- The settings of each tile, such as the name of a button, whether the clock shows seconds, the minutes of a timer, and whether a picture is chosen
- What kind of thing a button opens: only whether it is an app, a file or link, keys, a page, and so on
- Which of events, AI agents, and usage are not set up yet
- Colors and themes, including the names of saved themes
- The names of installed apps

It does not give events, the names and URLs of calendars, the locations that buttons open, the keys they send, or pictures and their paths and names.

What it gives goes to the provider of that AI. Please check the privacy policy of the provider. This feature is also off at first.

## Information from the Microsoft Store

Microsoft shows the following to developers of apps on the Microsoft Store. Skimado does not collect or send it.

- Totals of downloads, installs, and uninstalls, and how long and how often the app was used, by country or region and by app version
- Totals by age group and gender of the people who got the app. Those Microsoft does not know are counted as "unknown"
- Records of crashes and freezes: the date and time, country or region, versions of the app and Windows, and the type and model of the device. Technical records to find where it happened (stack traces and CAB files) may be included
- Ratings and reviews written on the Store, with the name shown on the Store and the country or region

The developer uses these to fix problems and improve the app. The technical records of a crash may, without intention, contain part of the information in use at that time.

What Microsoft collects is handled under the [Microsoft Privacy Statement](https://www.microsoft.com/privacy/privacystatement). You can change how much diagnostic data Windows sends in "Privacy & security" in Windows Settings.

If you built Skimado from source, the developer does not receive any information from the Store.

## Sharing with others

Other than what is written above, information is not given to anyone else. It is not sold.

## Managing and deleting information

- You can see and change the settings at any time in the settings window. You can also open the settings file from "General".
- You can remove calendars and turn off add-ons in the settings.
- So that changes by an AI can be undone, the settings before each change are kept in `config.ai-undo.json`, in the same place as the settings. Up to 20 changes are kept. In the settings window you can undo those within 24 hours. After 24 hours they are not deleted automatically, and an AI may still be able to undo them if you ask. To delete them, delete this file.
- If you installed Skimado from the Microsoft Store, uninstalling it also deletes the settings, these records, and the logs.
- If you built it from source, first turn off starting with Windows on the "General" page, then delete the folders `%APPDATA%\Skimado` and `%LOCALAPPDATA%\Skimado`. If you do not turn it off, the entry stays in Windows.
- If you connected Claude Code or Codex, the connection stays in the settings of that product. Remove it with `claude mcp remove skimado` or `codex mcp remove skimado`.
- Files that start with `skimado-` and end with `.lock` may remain in the temporary folder (`%TEMP%`). They are empty, and you can delete them.
- You can take back the permission to read notifications in "Privacy & security" in Windows Settings.

## Changes

When this policy changes, this page and the date at the top are updated.

## Contact

Use the [contact form](https://www.kuro7983.com/contact). How the information you write there is handled is explained in the [privacy policy of the site](https://www.kuro7983.com/privacy).

You can also report problems in [GitHub Issues](https://github.com/blackflame7983/skimado/issues). Anyone can read them, so please do not include personal information.
