# Instrument apps in the Hub menu

Any instrument app can make the Hub's menu bar **Instrument** list show it at all times, even when
it is not running. Clicking the entry launches the app (`open -b <bundle id>`), brings it to the
front and picks it as soon as its standalone links (10 s limit; a pick the user makes meanwhile
wins). DECISIONS #26 (PRK-4) and #27 (this registry).

## Opting in: Info.plist

Add one dictionary to the app bundle's `Contents/Info.plist`:

```xml
<key>AvocadoHubInstrument</key>
<dict>
	<key>name</key><string>PRK-4</string>
	<key>link</key><string>prk4-socket</string>
</dict>
```

| key | value |
|---|---|
| `name` | menu label, 1..40 characters (leading/trailing spaces trimmed) |
| `link` | how the Hub talks to the app: `prk4-socket` = the PRK-4 Unix-socket link protocol v1 (`LINK_PROTOCOL.md`), the app's instances appear as `prk4:<pid>-<instance>`; `drums-tcp` = LAUNCHCONTROL DRUMS' TCP editor link (DECISIONS #7, unchanged), the app is the one `drums` choice while that link is up |

`CFBundleIdentifier` is required (it is the launch target and the menu id). A bundle with an
unknown `link`, an empty or too long `name`, or no bundle id is skipped and logged.

## Discovery

- The Hub scans the `.app` bundles inside `/Applications` and `~/Applications` at start (on a
  worker thread), and inside their plain subfolders down to 3 levels (DFAM Companion installs to
  `/Applications/Avocado/Hardware Companions/`). It never descends into a `.app` and skips hidden
  entries (a leading `.`, such as the install script's `.X.new.app` temp copy) and symlinked
  folders (a link to `/` or a loop must not fan out; a symlinked scan root is fine). A non-`.app`
  folder such as `X.app.new` is simply walked as a plain subfolder, harmlessly. It reads each Info.plist's bytes and only runs `plutil` on those that
  contain `AvocadoHubInstrument`.
- Every 5 s it compares the mtimes of every scanned folder (roots and subfolders); installs replace a bundle (`rm` + `cp`), which
  touches the folder, so a new or removed app shows up within ~5 s. An in-place edit of an
  existing bundle's Info.plist is only seen after the next folder change or a Hub restart.
- One entry per bundle id; `/Applications` wins over `~/Applications`. Entries are sorted by name.
- A linked instance is that app's standalone when its pid's outermost `.app` is at the same path
  as the discovered bundle (not just the same folder name). It is then listed under the app's name (once per app) in place
  of the launch entry. Plugin instances inside DAWs keep their own entries.

## Current apps

| app | link | status |
|---|---|---|
| PRK-4 | `prk4-socket` | marker in PRK-4 `packaging/Info.plist`. Until that build is installed, the Hub's built-in PRK-4 entry (`/Applications/PRK-4.app`, `com.avocado.prk4`) stands in, so nothing disappears. The fallback matches only `/Applications/PRK-4.app`; a `~/Applications` copy needs the marker |
| LAUNCHCONTROL DRUMS | `drums-tcp` | marker in AvocadoDrums `packaging/Info.plist` (bundle id `com.avocadev.avocado-drums`, file still `AVOCADO DRUMS.app`). Link down: a launch entry (`launch:<bundle id>`) starts it, brings it to the front and picks `drums` once the link is up. Link up: the existing `pick:drums` entry (same menu id), clicking it picks and brings the app to the front. Until a marked build is installed, the built-in `drums` entry (listed only while the link is up) stays. Handover unchanged: the Hub never opens the XL 3 while `drums-device.lock` is held |
| DFAM Companion | none yet | will opt in once it speaks a Hub link |
