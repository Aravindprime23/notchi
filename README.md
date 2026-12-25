<p align="center"><img src="app/res/notchi.svg" width="96" alt=""></p>

<h1 align="center">Notchi</h1>

<p align="center"><b>A live notch for Windows.</b><br>
Your music, timers, tasks, files and batteries, one glance away at the top of the screen.</p>

<p align="center">
<a href="https://github.com/NiAlCa/notchi/releases/latest"><img src="https://img.shields.io/github/v/release/NiAlCa/notchi?label=release&color=ff8a3d" alt="Latest release"></a>
<a href="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml"><img src="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011-7b5cff" alt="Windows 10 and 11">
<img src="https://img.shields.io/badge/x64%20%7C%20arm64-2fbeb4" alt="x64 and arm64">
<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-lightgrey" alt="MIT licence"></a>
</p>

<p align="center"><b>English</b> · <a href="README.es.md">Español</a></p>

<p align="center"><img src=".github/readme/notchi-en.webp" width="780" alt="The notch opens from the clock and goes through music, Pomodoro, water, shelf and tasks, closes, and shows that the headphones connected"></p>

Closed, it is a small clock with your battery. Move the pointer onto it and it opens; turn the wheel to change page. When something happens, like plugging in the charger, it tells you for a moment and goes back to being a clock.

- **Light.** One program of about 2 MB, written in Rust, with no browser engine inside. With the notch closed and nothing moving it uses 0 % CPU and about 10 MB of memory.
- **Private.** Nothing leaves your PC except lyrics lookups, when you open the lyrics, and the calendars you choose to connect.
- **Out of the way.** It never takes the keyboard on its own, and it hides during full-screen games, videos and presentations.

## Install

1. Open [**Rusty Files**](https://github.com/gelenmedya/rustyfiles) → **Add-ons** → **Notchi** → **Install**.
2. Press **Open**.
3. The notch asks **"Start with Windows?"**. Choose Yes or No; you can change it later.

Rusty Files keeps it up to date; Notchi never updates itself. To open Settings, click the gear on the open notch or right-click its icon in the taskbar tray.

<details>
<summary><b>Without Rusty Files</b></summary>

Download the zip for your PC from the [latest release](https://github.com/NiAlCa/notchi/releases/latest) (`x64` for most, `arm64` for ARM), unzip it where you want to keep it and open `notchi.exe`.

- It is not code-signed, so Windows may warn you before opening it. The release has a `SHA256SUMS.txt` to check your download.
- Opened this way it turns on **Start with Windows** the first time. Turn it off in Settings → General.
- New versions are up to you: download the new zip and replace the file.

</details>

## What's inside

<table>
<tr>
<td width="50%"><img src=".github/readme/music-en.webp" alt="Music page: cover, title, progress bar and playback buttons"><br><b>Music</b><br>Cover, progress bar you can click, playback and volume. For Spotify, YouTube in your browser and any player that shows up in Windows' media controls.</td>
<td width="50%"><img src=".github/readme/lyrics-en.webp" alt="Lyrics next to the player, with the current line highlighted"><br><b>Lyrics</b><br>The words in time with the song. Click a line to jump there.</td>
</tr>
<tr>
<td><img src=".github/readme/video-en.webp" alt="Video page: wide thumbnail and 10-second buttons"><br><b>Video</b><br>The whole thumbnail, 10 seconds back and forward, and a button that brings its window to the front.</td>
<td><img src=".github/readme/pomodoro-en.webp" alt="Pomodoro page: ring, countdown, Break and Focus"><br><b>Pomodoro</b><br>Focus and breaks, with your own lengths. When one ends you hear it and the notch opens for a moment.</td>
</tr>
<tr>
<td><img src=".github/readme/shelf-en.webp" alt="Shelf page with an image, two documents and a folder"><br><b>Shelf</b><br>Drop files and folders on the notch, and drag them out anywhere. Removing one never deletes the file.</td>
<td><img src=".github/readme/clipboard-en.webp" alt="Clipboard page with the last copied texts, one of them pinned"><br><b>Clipboard</b><br>The last texts you copied. Click to copy again, pin the ones you reuse. What password managers mark as private is never saved.</td>
</tr>
<tr>
<td><img src=".github/readme/water-en.webp" alt="Water page: litres today, Drink button and hourly chart"><br><b>Water</b><br>Today's total against your goal, an hourly chart and optional reminders.</td>
<td><img src=".github/readme/devices-en.webp" alt="Devices page with the battery of a controller, a mouse, headphones and a keyboard"><br><b>Devices</b><br>The battery of Bluetooth headphones and mice, Xbox controllers and some wireless mice and keyboards. Off until you turn it on.</td>
</tr>
</table>

### Tasks, with a planner

Type a task and press Enter. Open the planner to see the month, drag a task to another day, and give it a time, a note, a colour list or a repeat.

<p align="center"><img src=".github/readme/planner-en.webp" width="780" alt="The planner: December calendar on the left, the tasks of the day and those without a date on the right"></p>

### Google Calendar and TickTick

Connect them in Settings → Calendars and they show up next to your own tasks, on the Tasks page and in the planner. They refresh every 10 minutes.

- **Google Calendar** (read-only, up to 5 calendars). On [calendar.google.com](https://calendar.google.com), on a computer: Settings → pick the calendar → *Integrate calendar* → copy the **Secret address in iCal format**. Google can take a while to put new events in that address.
- **TickTick**. On [ticktick.com](https://ticktick.com): your avatar → Settings → Account → **API Token**. You see the tasks that have a date; checking one completes it in TickTick. To add, edit or reopen a task, click it to open TickTick.

### It tells you, then leaves

Headphones, charger, low battery, a task that is due, water, Internet lost and back; and small displays for volume, brightness, Caps Lock and keyboard language. Turn off the ones you don't want.

<p align="center"><img src=".github/readme/notices-en.webp" width="830" alt="Six notices: headphones connected, charging, low mouse battery, a task due, time to drink water and the volume"></p>

### And when you leave the PC

**Bolitas** takes the clock's place: it blinks, looks around, falls asleep, and says hello when you come back.

<p align="center"><img src=".github/readme/closed-en.webp" width="830" alt="The closed notch with the time, with Bolitas awake and with Bolitas asleep"></p>

## Make it yours

Five styles, from solid black to liquid glass, plus one that follows Rusty Files' own backdrop and accent. Choose the display, the size (80 % to 160 %), which pages you see and in what order, or shrink the closed notch to a thin line. Everything changes at once.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/settings-dark-en.webp">
<img src=".github/readme/settings-light-en.webp" width="700" alt="Settings, Appearance: the five styles and the liquid glass sliders">
</picture>
</p>

<details>
<summary><b>Every setting</b></summary>

| Section | What you can change |
| --- | --- |
| **General** | Start with Windows · open on hover (fast, normal, slow) or on click · lift on hover · what a right-click does · language |
| **Display** | Which display shows the notch, or follow the main one · its size |
| **Appearance** | Style, and for the glass ones their blur, transparency, edge, colour and shadow · minimal · date and time format · hide in screenshots, screen sharing and full screen |
| **Pages** | Turn each page on or off and change their order · keep the clipboard history after closing |
| **Notifications and HUD** | Charger, headphones and Internet · volume, brightness, Caps Lock and keyboard language |
| **Devices** | Read wireless batteries · show them in the bar · low battery alert and its threshold |
| **Mascot** | Whether Bolitas appears, and after how long |
| **Music & video** | Synced lyrics · equalizer and video thumbnail on the closed notch |
| **Pomodoro** | Presets or your own lengths and names · what starts on its own · sound |
| **Water** | Daily goal and sip size · reminders: from, until and how often |
| **Tasks** | "It's time" alerts and how long Snooze waits |
| **Calendars** | Connect or remove Google Calendar and TickTick · sync now |

</details>

## Your privacy

- On its own, Notchi only connects to [LRCLIB](https://lrclib.net), to ask for a song's lyrics (title, artist, album and length), and only when you open the lyrics.
- If you connect a calendar, it also asks Google Calendar or TickTick directly, with no server in between. The secret address and the token are stored encrypted for your Windows user, and your events are never written to disk.
- It never asks for administrator rights.
- It never records what you type. To show Caps Lock and the keyboard language it looks at each key and lets it through; with those two displays off, it doesn't look at the keyboard at all.
- Your settings and data stay in `%APPDATA%\Notchi`.

## Questions

<details>
<summary><b>Does it work with my music player?</b></summary>

If it shows up in Windows' own media controls (the ones above the volume in Quick Settings), yes.
</details>

<details>
<summary><b>Do the glass styles cost more?</b></summary>

Yes. Frosted and Liquid copy what is behind the notch and keep the graphics card awake: count on about 75 MB of memory and some CPU. Classic, Smoked and Light are the light ones.
</details>

<details>
<summary><b>It covers something I need to click.</b></summary>

Right-click the notch to shrink it to a thin line, make it smaller in Settings → Display, or move it to another display. Only the notch itself catches the mouse; clicks around it go through.
</details>

<details>
<summary><b>How do I remove it?</b></summary>

Rusty Files → Add-ons → Notchi → Remove. Your settings stay in `%APPDATA%\Notchi`; delete that folder if you don't want them.
</details>

Something else, or something broken? [Open an issue](https://github.com/NiAlCa/notchi/issues).

## Licence

[MIT](LICENSE). If you use any part of Notchi in your own project, you must keep its licence notice, which credits **NiAlCa** and **Notchi** and links here. The images above were drawn by the app itself with made-up data.
