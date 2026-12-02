# iPhone setup (from Linux, no Mac)

The app is a SwiftUI package in `ios/LumoPhone`, built and signed on Linux with [xtool](https://github.com/xtool-org/xtool) and a free Apple ID. It needs iOS 26.1 or later.

Don't want to build it? A prebuilt `.ipa` is attached to each [GitHub release](https://github.com/santhoshkammari/lumo-rune/releases). Sideload it with any tool you trust.

## 1. One-time setup on the laptop

1. Install Swift 6.x from <https://swift.org/install/linux>.
2. Install the USB tools: `sudo apt install usbmuxd libimobiledevice-utils ripgrep`.
3. Download Xcode's `.xip` from <https://developer.apple.com/download/all> (any Apple ID). xtool takes the iOS SDK from it.
4. Install xtool (the AppImage from its releases page), then run `xtool setup`. Choose **Password** login with a free Apple ID and point it at the `.xip`.

## 2. One-time setup on the phone

1. Plug it in by USB and tap **Trust**. `idevice_id -l` should list it.
2. Turn on Developer Mode: **Settings → Privacy & Security → Developer Mode**, then restart.
3. After the first install, trust your developer profile: **Settings → General → VPN & Device Management**.

## 3. Use your own bundle ID

Apple IDs can't share bundle IDs. Edit `ios/LumoPhone/xtool.yml`:

```yaml
bundleID: com.<you>.LumoPhone
```

## 4. Build and install

With the phone plugged in and unlocked:

```sh
ios/scripts/install.sh          # build, sign, install; prints "installed on the phone"
# or
cd ios/LumoPhone && xtool dev
```

`ios/scripts/build.sh` compiles only. `ios/scripts/ipa.sh` packages the last build as an `.ipa`.

Free-account installs expire after **7 days**. Run the install again to renew.

## 5. Connect to your laptop

1. On the laptop, run `lumo-rune serve --remote`. It prints a public `https://lumo-….` URL. Without `--remote`, use `http://<laptop-ip>:7744` on the same Wi-Fi.
2. In the app, add a workspace with that URL and the token from `~/.config/lumo/serve.token`.

The remote URL is a blind TLS tunnel (OpenTunnel): encryption ends on your laptop, so the relay sees nothing. It works on mobile data, with no VPN and no shared Wi-Fi. You can save several laptops and switch between them from the drawer.

## What the app does

- **Home**: unreads, channels, DMs and agents.
- **Channels and DMs**: read, post, tag agents. A message to a busy agent steers or queues it.
- **Agents**: OpenCode sessions with Working, Unread, Done and Archived filters. Swipe to mark read or unread, archive or stop. Open one for the live transcript and to send prompts.
- **Code**: worktree changes, stage, diff, commit, pull and push.
- **PRs**: local and GitHub PRs and issues; approve, request changes, merge, talk to agents.
- **Dictation**: the mic left of Send records on the phone, shows live words and dot waves, and ✓ puts the text in the box. The first use asks for microphone access. Apple's speech model is shared by all apps, so if Hex or another app installed it nothing downloads; otherwise Preferences › Dictation shows its status and a Download button (iOS 26 or later).
- **Dash** tasks, Lumo chat, Usage, Fuel, Automations.
- **Notifications** for agent replies and mentions.
- **Open laptop files**: tap a path in a message to view the file.

The phone stores no data of its own. Everything comes from `lumo-rune serve` on your laptop.
