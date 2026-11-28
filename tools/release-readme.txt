MotionLaunch {VERSION}
==================

A fast keyboard launcher for Windows 10/11, part of the Motion suite.

INSTALL
1. Make a folder, e.g. %LOCALAPPDATA%\Programs\MotionLaunch, and put MotionLaunch.exe in it.
   (Or install it from MotionHub, which keeps it up to date for you.)
2. Double-click MotionLaunch.exe. The search bar appears; after that, press Alt+Space.
3. Tray icon > Settings... > General > turn on "Start with Windows".
   (Do this after moving the exe to its final folder: Windows remembers the exact path.)

USE
- Type an app, file, sum (15% of 80), web search (yt lofi), system command (lock, restart),
  your snippets/commands (Settings > Snippets), or "music" for media controls.
- Enter opens, Ctrl+Enter shows a file in its folder, Esc closes, arrow keys / Tab move.

LOOK AND FEEL
- 9 themes (Midnight, Daylight, Ember, Ocean, Aurora, Sunset, Forest, Sakura, Graphite):
  tray icon > Theme, or Settings > Appearance. Your own themes go in %APPDATA%\Motion\themes.
- Opening animation: Wave, Ripple or Grow (Settings > Appearance > Motion).
  "Reduced" animations turns all motion off.
- New in 1.2.0: follows the theme shared by all Motion apps (e.g. picked in MotionHub),
  and shares the one you pick here. Turn it off in Settings > Appearance >
  "Follow the Motion suite theme".

UPDATE
Quit MotionLaunch from the tray, replace MotionLaunch.exe, start it again.
Your settings are kept.

UNINSTALL
1. Settings > General > turn off "Start with Windows".
2. Quit from the tray and delete the exe.
3. Optional: delete %APPDATA%\MotionLaunch (settings) and %LOCALAPPDATA%\MotionLaunch (caches).
   Shared themes live in %APPDATA%\Motion\themes.

Built with Rust, egui/eframe, global-hotkey, tray-icon, window-vibrancy, nucleo-matcher,
notify, serde, toml and the windows crate. Licences: see THIRD-PARTY-NOTICES.txt.
