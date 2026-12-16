# Alien Control Panel

> **Unofficial.** An independent open-source project, not made, endorsed or supported by Dell or Alienware.

Fan control, AlienFX lighting and per-game profiles for Alienware laptops. A small, open replacement for the parts of Alienware Command Center that people actually use, built with Tauri 2, Rust and React.

- **Fans that hold the speed you set.** Pick a fixed percentage or a temperature curve per fan. Alien Panel measures the real RPM every second and keeps correcting until the fan is on target, instead of sending one value and hoping.
- **Lighting.** Per-zone colors and brightness for the keyboard, rear lights, power button and logo, with a live preview of the machine. Fn+F7 steps the brightness off, 50%, 100%, as it does with AWCC; another key can be set in Settings. Effects: Breathing, Color cycle, Morph and Rainbow wave, per profile, at three speeds.
- **Shortcuts and themes.** Save a lighting look as a theme, and give themes, presets, G-Mode, Turbo Boost and brightness a key combination in Settings. They work in any program, and keys are only watched, never blocked, logged or stored, except the ones you record. There is no default for the laptop's own G-Mode key: record it like any other key.
- **Game library.** Finds installed games from Steam, Epic, Xbox, GOG, Ubisoft Connect and Riot, or any `.exe` you add. Give a game its own thermal preset (say Performance while you were on Quiet), fan settings, keyboard colors and Turbo Boost setting, or set them once for all games. They apply when the game starts, and your Desktop profile and preset come back when it closes.
- **Stop Alienware Command Center** while Alien Panel runs, so its agents can't override your fans. Its services are restored when you quit.
- **Turbo Boost off switch** for a cooler, quieter CPU.
- **Battery saver.** While Windows battery saver is on, Turbo is off, the preset is Quiet, effects pause and the lights stay at 50% or less, in games too. Can be turned off in Settings.

## Supported machines

Fan control uses the `AWCCWmiMethodFunction` WMI interface that Alienware Command Center itself uses, so it should work on any Alienware or Dell G-series laptop that has it (roughly 2019 onwards). Fans, sensors and thermal profiles are discovered at runtime, not hard-coded.

| Model | Fans | Lighting |
| --- | --- | --- |
| Alienware m15 R6 | Tested | AlienFX v4, named light map |
| Alienware m15 R5 | Should work, untested | Named light map, untested |
| Other m15 / m17 / x15 / x17 / Area-51m, Dell G15 / G16 | Should work, untested | v4, v5 and v6 devices are detected; a guided setup finds out which light is which |
| Older models with 9 or 12-byte lighting reports (v2/v3) | Should work | Not supported yet |

On a model without a light map, open **Lighting** and press **Start light setup**. It flashes the lights one by one, asks what each one is (keyboard, back light, alien head, power button, something else or nothing), and lets you put the keyboard zones in order. Until the setup is done, effects stay off on v4 and v6 devices and the lights show their static colors: the power button glitches when it is animated, and the app can't know which light it is. Afterwards, effects skip the power button and any light you didn't identify. RGB keyboards (v5) have no power button, so their effects work right away. You can run the setup again at any time, on any model.

After the setup, **Copy light list** copies the model name, the device ID, the AlienFX version and what each light is. The app never sends it anywhere, but you can [post it as an issue](https://github.com/KojiDess/alien-control-panel/issues) so your model can be built in. Light maps are also very welcome as pull requests (`src-tauri/src/lighting/mod.rs`, `known_map`).

## Install

Download the installer from Releases and run it. Alien Panel asks for administrator rights at launch, because the fan interface and the AWCC services need them. It lives in the tray; quitting from the tray hands the fans back to the BIOS.

Settings are stored in `%APPDATA%\Alien Control Panel\settings.json`. Entries the app can't read are skipped and the rest is kept; the original file is saved next to it as `settings.json.bad-…` (the newest five are kept).

## Updates

The app checks this repo's latest release at launch and every 6 hours. When there's a newer version it asks first, then downloads and installs it. Before installing, it hands the fans back to the BIOS and restores AWCC and Turbo Boost. Updates are signed, and the app refuses any download whose signature doesn't match the public key built into it.

## How fan control works

The BIOS only accepts a *boost* on top of its own fan curve, and only reliably in the Custom thermal profile. When you set a fan, Alien Panel switches to Custom, then every second compares the measured RPM with your target and nudges the boost up or down until they match. If the BIOS curve alone is already above your target (a hot CPU), the fan can't go lower; the UI says so, and turning Turbo Boost off is usually what brings it down.

Safety: if any sensor passes 95°C, every fan goes to full speed until it is back under 85°C. On quit, or on the next start after a crash, fans go back to BIOS control and the original thermal profile, AWCC services and Turbo Boost setting are restored from journals in the settings folder.

## Build

Requirements: Node 20+, Rust (stable, MSVC), Visual Studio Build Tools with the C++ workload, WebView2.

```powershell
npm install
npm run tauri dev      # runs unelevated against a simulated laptop
npm run tauri build    # release build, asks for admin when started
```

`npm run dev` alone serves the UI in a browser with a mock backend. Add `?unmapped` to its address for a model without a light map. Set `ALIEN_PANEL_SIMULATE=1` to force the simulator in any build, or `ALIEN_PANEL_SIMULATE=unmapped` for one without a light map. `cargo test` in `src-tauri` runs the protocol and controller tests, and `npm test` the lighting logic of the UI (Node 22.18 or newer).

To publish a release, bump the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, optionally write `release-notes/<version>.md`, commit, then run `npm run release`. It builds, signs with the key in `~/.tauri/alien-control-panel.key` (or `TAURI_SIGNING_PRIVATE_KEY`), and uploads the installer, its signature and `latest.json`. Keep a backup of that key: without it, installed copies can't be updated anymore.

If the build fails with `LNK1104` in a deep folder, set `CARGO_TARGET_DIR` to a short path such as `C:\ft`.

## Credits

- Lighting protocol layouts follow [alienfx-tools](https://github.com/T-Troll/alienfx-tools) by T-Troll (MIT).
- The WMI thermal interface is documented by the Linux `alienware-wmi` driver.

Alien Control Panel is not affiliated with, endorsed by or supported by Dell or Alienware. Alienware is a trademark of Dell Inc. Use at your own risk.
