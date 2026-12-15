# Alien Control Panel

> **Unofficial.** An independent open-source project, not made, endorsed or supported by Dell or Alienware.

Fan control, AlienFX lighting and per-game profiles for Alienware laptops. A small, open replacement for the parts of Alienware Command Center that people actually use, built with Tauri 2, Rust and React.

- **Fans that hold the speed you set.** Pick a fixed percentage or a temperature curve per fan. Alien Panel measures the real RPM every second and keeps correcting until the fan is on target, instead of sending one value and hoping.
- **Lighting.** Per-zone colors and brightness for the keyboard, rear lights, power button and logo, with a live preview of the machine.
- **Game library.** Finds installed games from Steam, Epic, Xbox, GOG, Ubisoft Connect and Riot, or any `.exe` you add. Give a game its own keyboard colors, fan settings and Turbo Boost setting; they apply when it starts and go back to your Desktop profile when it closes.
- **Stop Alienware Command Center** while Alien Panel runs, so its agents can't override your fans. Its services are restored when you quit.
- **Turbo Boost off switch** for a cooler, quieter CPU.

## Supported machines

Fan control uses the `AWCCWmiMethodFunction` WMI interface that Alienware Command Center itself uses, so it should work on any Alienware or Dell G-series laptop that has it (roughly 2019 onwards). Fans, sensors and thermal profiles are discovered at runtime, not hard-coded.

| Model | Fans | Lighting |
| --- | --- | --- |
| Alienware m15 R6 | Tested | AlienFX v4, named light map |
| Other m15 / m17 / x15 / x17 / Area-51m, Dell G15 / G16 | Should work, untested | v4, v5 and v6 devices are detected; lights are numbered until you name them |
| Older models with 9 or 12-byte lighting reports (v2/v3) | Should work | Not supported yet |

On a model without a light map, open **Lighting**, select a light and press **Identify**: it flashes so you can find it, then rename it and mark which lights belong to the keyboard. Light maps for more models are very welcome as pull requests (`src-tauri/src/lighting/mod.rs`, `known_map`).

## Install

Download the installer from Releases and run it. Alien Panel asks for administrator rights at launch, because the fan interface and the AWCC services need them. It lives in the tray; quitting from the tray hands the fans back to the BIOS.

Settings are stored in `%APPDATA%\Alien Control Panel\settings.json`.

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

`npm run dev` alone serves the UI in a browser with a mock backend. Set `ALIEN_PANEL_SIMULATE=1` to force the simulator in any build. `cargo test` in `src-tauri` runs the protocol and controller tests.

If the build fails with `LNK1104` in a deep folder, set `CARGO_TARGET_DIR` to a short path such as `C:\ft`.

## Credits

- Lighting protocol layouts follow [alienfx-tools](https://github.com/T-Troll/alienfx-tools) by T-Troll (MIT).
- The WMI thermal interface is documented by the Linux `alienware-wmi` driver.

Alien Control Panel is not affiliated with, endorsed by or supported by Dell or Alienware. Alienware is a trademark of Dell Inc. Use at your own risk.
