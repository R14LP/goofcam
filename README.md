# Goofcam

**Face effects for any program that uses a webcam.** Goofcam takes your camera, puts an effect on it, and shows up in Discord, Zoom, Teams, OBS or your browser as a camera of its own. Free, open source and written in Rust, for Windows 11 (64 bit).

[Türkçe](README.tr.md) · [Download](https://github.com/R14LP/goofcam/releases/latest)

![The Goofcam window](docs/interface.png)

## What it does

- **67 effects.** A dog that licks the screen, a cat that pops its mouth open, your face on a potato, pickle or banana, heart eyes, big mouth, face swap, makeup, neon, new backgrounds, datamosh and more.
- **Objects that follow your head.** Hats, ears and glasses turn with you, and some effects react when you open your mouth.
- **An effect editor.** Make your own effects on your live picture, without writing code.
- **Works with many cameras.** Webcams, network cameras (RTSP) and other virtual cameras such as OBS Virtual Camera.
- **Small and quick.** Effects are drawn on the graphics card. The camera is off while nobody uses it.
- **Private.** Everything runs on your computer. There is no account and no tracking, and the program connects to nothing except network cameras that you add yourself.

![Some of the effects](docs/effects.png)

## Install

1. Download `GoofcamSetup-0.6.2.exe` from the [releases page](https://github.com/R14LP/goofcam/releases/latest) and run it. It asks for administrator rights once, for the virtual camera.
2. Open Goofcam, then choose your camera and an effect.
3. Choose **Goofcam** as the camera in your video program.

The installer is not signed, so Windows may show a warning: *More info → Run anyway*. If you would rather not trust it, you can [build it yourself](#build).

## Use

- The star on an effect adds it to your favorites. `Ctrl+Alt+1…9` switches between them from anywhere, `Ctrl+Alt+0` turns the effect off.
- Any effect can have its own key combination, in the bar under the picture.
- Closing the window keeps Goofcam running next to the clock. Right-click its icon to quit.

### Network cameras (RTSP)

Open the settings, type the address of the camera and press **Add**, for example:

```
rtsp://user:password@192.168.1.20:554/stream
```

The address is in the manual or app of the camera. H.264, H.265 and motion JPEG work. H.265 needs the *HEVC Video Extensions* from the Microsoft Store.

The address is stored with its password, unencrypted, in `%APPDATA%\Goofcam\settings.json`. Remove the password before you share that file.

### Datamosh

These effects smear one moment of the picture into the next. Choose a Datamosh card and move.

| Button | Key | What it does |
|---|---|---|
| Stretch | `S` | Applies every movement four times |
| Glide | `G` | Repeats the last movement over and over |
| Break | `B` | Holds the picture, with the live camera half visible on top |
| Clean | `C` | Starts again from a fresh picture |

Click a button to switch it on or off, or hold its key while the Goofcam window is active. The idea comes from [Supermosh](https://supermosh.github.io/live); the code here is our own.

## Make an effect

![The effect editor](docs/editor.png)

Open **Goofcam Effect Editor** from the start menu, or from *Your Effects* in Goofcam. Start from a template or a built-in effect, then work directly on your camera picture: drag things, resize them, bend the face, paint on it with the brush. Freeze the picture to work in peace, or use a photo.

**Save** puts the effect into Goofcam. **Give to others** writes one `.zip` file that opens in anybody's editor.

An effect is a folder with an `effect.json` file and pictures. The format is described in [EFEKT-YAPIMI.md](EFEKT-YAPIMI.md) (in Turkish).

## Build

You need Rust, the Visual Studio Build Tools (C++ and the Windows SDK) and Git Bash. The installer also needs Python and Inno Setup 6.

| Task | Command |
|---|---|
| Run | `cargo run --profile fast` |
| Run the editor | `cargo run --profile fast -p goofcam-editor` |
| Test | `cargo test --profile fast --workspace` |
| Look at an effect | `cargo run --profile fast --example icons -- dog` (writes `target/look/dog.png`) |
| Build the installer | `sh installer/build.sh` |

Other programs can only see the camera after the installer has set it up.

| Folder | Contents |
|---|---|
| `app` | The program: cameras, face tracking, effects, virtual camera, interface |
| `editor` | The effect editor, a separate program |
| `assets` | Built-in effects and the face models |
| `vendor/virtualcam` | The virtual camera library, with our changes listed in `GOOFCAM-CHANGES.md` |
| `installer`, `tools` | The installer, and scripts for artwork and models |

## How it works

Media Foundation reads the camera into a Direct3D 11 texture. Small neural networks find the face and follow 478 points on it. The effect is then drawn on the graphics card, layer by layer, and handed to Windows as a virtual camera. Only effects that need the face pay for the tracking.

## Pictures and licence

The code is under the [MIT licence](LICENSE).

The people on the cards do not exist: they and most of the objects were made with an image generator, and the rest is drawn by scripts in `tools`. The virtual camera is based on [virtualcam](https://github.com/User0x0100/virtualcam) (MIT). The face models come from [Google MediaPipe](https://ai.google.dev/edge/mediapipe) (Apache 2.0). The licences of all other libraries are in `THIRD-PARTY.txt` in the installation folder.

Goofcam is not connected to Snap Inc.
