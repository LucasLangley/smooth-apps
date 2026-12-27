# Smooth Apps

[Português](README.md)

More than twenty everyday Windows 11 programs rewritten in Rust, with the glass and the springs of [Smooth](https://github.com/fursonek/smooth): every movement has weight, can be interrupted halfway and carries on from where it was.

They speak Portuguese and English, following the language of Windows.

![Smooth Files](docs/img/files.png)

| | |
|---|---|
| **Smooth Files**: files, with tabs, search, side-by-side folders, zip, 7z and rar | **Smooth Photos**: images, zooming at the pointer |
| **Smooth Tasks**: processes, services and performance | **Smooth Calc**: standard, scientific, programmer and units |
| **Smooth Notes**: a notepad with tabs | **Smooth Clock**: clock, alarm, timer and stopwatch |
| **Smooth Snip**: captures, draws, reads the text and records the screen | **Smooth Play**: music and video |
| **Smooth Voice**: records the microphone or the computer | **Smooth Paint**: drawing and image editing |
| **Smooth Terminal**: PowerShell, CMD, Git Bash and WSL | **Smooth Settings**: the most used Windows settings |
| **Smooth PDF**: reads, searches, highlights and prints | **Smooth Find**: finds any file as you type |
| **Smooth Disk**: what takes up space, in blocks | **Smooth Emoji**: emoji and symbols |
| **Smooth Zones**: windows arranged in zones | **Smooth Send**: swaps files with your phone over Wi-Fi |
| **Smooth Desk**: the desktop, on every screen | **Smooth Clip**: cuts and joins videos |
| **Smooth Pass**: a password vault, only on your computer | **Smooth Mail**: mail from any IMAP provider |
| **Smooth Calendar**: events, reminders and subscribed calendars | **Smooth Update**: finds and installs new versions |

## Install

1. Download `smooth-apps.zip` from the [releases](../../releases/latest) page and extract it.
2. Open PowerShell in the extracted folder and run:

```powershell
powershell -ExecutionPolicy Bypass -File .\instalar.ps1
```

It installs for your user only and does not ask for an administrator. It copies the programs to `%LOCALAPPDATA%\Programs\Smooth Apps`, adds them to the Start menu and makes **folders, drives and Win+E** open in Smooth Files. Add `-SemPastas` to leave folders with Explorer.

Add `-ComJanela` to make the **open and save windows of other programs** Smooth Files too, and `-SemJanela` to go back. It is optional because Windows then loads our unsigned library inside every program that opens those windows.

The programs are not digitally signed, so Windows may warn that it does not know the author.

**Uninstall:** Settings → Apps → Smooth Apps, or `instalar.ps1 -Remover`.

## Good to know

- Forgetting the master password of Smooth Pass means losing the vault. Keep a copy elsewhere.
- Smooth Mail needs an app password for Gmail, iCloud and Yahoo. Outlook.com and Hotmail do not work yet.
- Smooth Send does not encrypt what goes through your network. Use it on Wi-Fi you trust.

## Build

Needs Rust 1.90 or newer, with the Visual Studio C++ tools.

```powershell
cargo test --profile fast --workspace
powershell -ExecutionPolicy Bypass -File .\empacotar.ps1
```

## License and credits

[GPL 3](LICENSE) only. The look and the animations come from [Smooth](https://github.com/fursonek/smooth); `vendor/motion`, `vendor/shapes` and `vendor/compose` are its code, under MIT or Apache 2.0, with small changes.

An independent project, not affiliated with the author of Smooth or with Microsoft. Windows is a trademark of Microsoft.
