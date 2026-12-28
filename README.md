<img src="assets/AppIcon.png" align="right" width="88" height="88" alt="">

# File Shuttle

File Shuttle is a native macOS app for transferring files between your Mac and Android over USB or Wi-Fi. Browse folders side by side, preview files before you copy them, or open Android storage in Finder.

## Get started

If you have a disk image (`.dmg`), open it and drag **File Shuttle** to **Applications**. Launch the app from there. You can also [build from source](#build-from-source).

The app opens in Vietnamese on first launch. To switch languages, press `⌘,` to open **Settings** and select **English** at the top of the window. File Shuttle remembers your choice.

## Connect a device

Press `⌘N` to open **Add Device**. MTP support is built in. For USB debugging or Wi-Fi, install Android SDK Platform-Tools on your Mac.

| Connection | Steps |
| --- | --- |
| **USB · MTP** | Connect your Android device with a USB data cable. Unlock it, tap the USB notification, and select **File Transfer**. |
| **USB · ADB** | Enable **USB debugging** in **Developer options**. Connect the cable and approve the prompt on Android. |
| **Wi-Fi** | Connect both devices to the same Wi-Fi network. On Android 11 or later, open **Developer options → Wireless debugging**. Use your device to scan the QR code on your Mac, or enter the pairing address, port, and six-digit code in File Shuttle. |

If your paired device is missing from the list, open the **IP Address** tab in File Shuttle. Enter the IP address and connection port from the main **Wireless debugging** screen on Android.

File Shuttle looks for `adb` in the Android SDK, common installation directories, and your `PATH`. To specify a custom location, set `FILE_SHUTTLE_ADB` to the full path of the `adb` executable before launching the app from Terminal.

## Copy files and folders

1. Choose your device under **Devices** (`⌘1`) and open **Browse Files** (`⌘2`).
2. Open the source and destination folders. The left pane shows your Mac and the right pane shows Android.
3. Select one or more files or folders. Drag them to the other pane or use **Send to Android** or **Copy to Mac**.

The status bar shows progress, transfer speed, and a **Cancel** button. If the destination already contains `photo.jpg`, File Shuttle saves the incoming copy as `photo 2.jpg` so you keep both files.

To use Finder, choose **Show in Finder** under **Devices**. File Shuttle mounts the selected drive and opens it in Finder. Choose **Eject Drive** when you're done.

## Preview files

- **Inline preview** — Click a file in either pane to preview it below the list. Use `↑` and `↓` to browse, or click **×** to close the preview. Double-click a file to open it in its default app.
- **Expanded preview** — Click **Expand** or press `Space`. Use `←` and `→` to move between files. Press `Esc` or `Space`, click **×**, or click outside the preview to return to the inline view.
- **Multiple files** — Select several files and press `Space` to browse only those files. Closing the preview preserves your selection.
- **Quick Look** — Right-click a file and choose **Quick Look** to preview it in a separate window. For Android files, File Shuttle mounts the drive in Finder if needed.

| File type | Preview behavior |
| --- | --- |
| Images, PDFs, and office documents | File Shuttle uses macOS Quick Look. For Android files up to 128 MiB each, it makes a temporary copy and removes it when you switch files or close the preview. |
| Video and audio | The macOS player streams from Android on demand, including when you seek. Supported formats and codecs depend on macOS. |
| Text, code, Markdown, JSON, CSV, and logs | The preview shows the first 256 KiB. It reads UTF-8 text and UTF-16 text with a byte order mark. **Copy Text** copies the displayed text. |

## Build from source

To build File Shuttle on macOS, install the Rust toolchain with Cargo and the Xcode Command Line Tools. The packaging script builds the release binary and creates a locally signed `File Shuttle.app` in the project directory.

```sh
git clone https://github.com/longtt2512/file-shuttle.git
cd file-shuttle
bash scripts/make_app.sh
open "File Shuttle.app"
```

You can also launch the release build directly with Cargo from the project directory.

```sh
cargo run --locked --release
```
