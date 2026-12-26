# ImageJ-rs

[日本語版](README_ja.md)

ImageJ-rs is an in-progress Rust reproduction of ImageJ 1.54u. The goal is to keep ImageJ's familiar windows and workflows while reproducing its image processing and measurements as closely as possible. The original Java implementation in [`original_imagej/`](original_imagej/) is the reference for behavior, and automated tests compare Rust results with that implementation.

This is a development project, not a complete replacement for ImageJ or Fiji. There is no packaged release yet; build it from source.

## Try the desktop app

You need a recent Rust toolchain, Python 3, `zsh`, and a JDK providing `java`, `javac`, and `jar`. Development and verification currently take place natively on macOS with JDK 27. On Linux, the full `./tools/verify.sh` gate and the app's real X11 window have been validated inside the Docker desktop environment (Ubuntu Xfce arm64, OpenJDK 25); see [Docker desktop CI](#docker-desktop-ci). Other platforms and JDK versions have not been verified.

```sh
git clone https://github.com/YokoSpace/ImageJ-rs.git
cd ImageJ-rs
./tools/oracle/build_oracle.sh
cargo run --release -p ij-app
```

To open a TIFF at startup:

```sh
cargo run --release -p ij-app -- /path/to/image.tif
```

You can also use **File → Open** for TIFF, PNG, JPEG, BMP, and GIF images. For a quick tour without an image file, choose **File → New → Image...**, select an 8-bit ramp, draw a rectangle, and select **Analyze → Measure** to see the Results window. The TIFF reader handles PackBits, Deflate, and LZW compression for its supported image types. The app is still being developed, so save a copy of valuable images before editing them.

## What works today

- A desktop toolbar, separate image windows, zoom, a Results window, and ImageJ-style status and image information.
- 8-bit grayscale and indexed color, 16-bit grayscale, 32-bit float, and RGB image data; multi-slice stacks and C/Z/T dimensions in the data model and TIFF round trips.
- All 14 toolbar tools are enabled, including point, angle, segmented and freehand lines, Text, and Color Picker. The ROI Manager can store, select, delete, and measure selections.
- Display range, Brightness & Contrast, threshold controls with live histogram previews and mask conversion, binary Erode/Dilate/Open/Close, measurements, and macro recording for supported commands.
- Edit → Cut, Copy, Paste, Clear, Fill, and Draw with foreground and background colors, ROI masks, and Undo.
- File → New → Image, Edit → Clear Outside and Selection → Create Mask/Create Selection, Image → Transform flips and rotations, and Image → Adjust → Size. Auto Threshold supports 32-bit float images and stack histograms.
- Crop, Duplicate, 8-bit/16-bit/32-bit/RGB type conversion, Set Measurements, Set Scale, Analyze Particles, Histogram, Plot Profile, 14 Process → Math operations, and Image Calculator. Supported filters, math operations, and binary conversions can process stacks.
- TIFF, PNG, and JPEG opening and saving, plus Results table export. PNG and TIFF preserve pixels on supported lossless round trips; JPEG uses lossy compression.
- Hyperstack C/Z/T navigation, slice animation, and the ImageJ-style native macOS menu bar (the in-window menu is used on other platforms).
- A Java compatibility path for a **limited subset** of classic ImageJ plug-ins and an API for Rust image plug-ins, described below.
- Convert between images and stacks, edit C/Z/T axes, split and merge channels, project a Z stack, threshold indexed images, enhance contrast, and run FFT and Inverse FFT.
- Create and measure composite ROIs (ShapeRoi) from masks with holes or separate regions. Analyze → Calibrate offers Straight Line and Invert for density calibration. You can also keep or remove an existing calibration.
- Subtract Background supports rolling ball and sliding paraboloid, with preview and stack processing.
- Find Maxima offers six outputs including Single Points, Maxima Within Tolerance, Segmented Particles, Point Selection, List, and Count.
- Read and write BMP, GIF, and image sequences. GIF export writes all slices. Frame delays and loop counts are lost, and color reduction above 256 colors can differ from Java.
- Raw import requires explicit dimensions and layout. Packed bitmaps, planar RGB, and virtual stacks are unsupported. Raw export omits headers and gaps. Text Image exports the active slice and reads UTF-8 numeric matrices without Java hexadecimal floating-point literals.

**Run only trusted `.ijm` files in Macro Editor.** You can edit and replay recorded macros in Java. Macro Results appear separately from the desktop measurement table. Macros run without a sandbox and can modify files.

The [command ledger](docs/command_ledger.md) marks the original verification targets as RustTier1 and additional tested native commands as RustNative. JavaBridge identifies remaining Java registrations without guaranteeing execution. Some TIFF variants and specialized operations are unsupported. Text uses a built-in bitmap font.

## Benchmarks

Gaussian blur on a 1024×768, four-slice, 8-bit noise image took 4.29 ms in Rust and 9.88 ms in ImageJ 1.54u. Rust was about 2.3 times as fast in this workload. Every run produced matching pixel hashes.

![Gaussian blur processing time and peak process memory in Java and Rust](docs/benchmarks/gaussian/gaussian-comparison.png)

These measurements used an Apple M4 Pro, macOS, a Rust release build, and OpenJDK 27. Both programs had a thread limit of 14. The 8-bit stack values are medians of five processes; each process ran three warmups and ten measured operations.

Peak RSS includes the runtime and temporary buffers. Parallel Rust used more memory than sequential Rust. The [benchmark notes](docs/benchmarks/gaussian/README.md) include the other workloads, raw samples, and commands to reproduce the results.

## Classic ImageJ plug-ins

The **Plugins → Installed Plugins** window can scan a classic ImageJ plug-ins directory and inspect entries. After a catalog has been scanned and inspected, it is cached and compatible entries also appear directly in the **Plugins** menu for one-click execution. A separate Java process runs supported plain `PlugInFilter` classes on 8-bit, 16-bit, 32-bit, and RGB images. It handles single slices and ordinary stacks, including filters that declare `DOES_STACKS`. One standard `GenericDialog` with numeric, string, choice, and checkbox fields can be shown in egui. Compatible filters can also receive indexed images, hyperstacks, and in-bounds area ROIs. Palette and filter flag restrictions apply, and complex dialogs remain unsupported.

Plug-ins do **not** run in a security sandbox. Run only code you trust. The [`ij-plugin-api` crate](crates/ij-plugin-api/) also provides a typed Rust image plug-in interface with transactional document updates.

## Verify the implementation

```sh
./tools/verify.sh
```

This checks the untouched Java reference, builds the ImageJ 1.54u oracle, runs Rust tests including differential comparisons and the Phase 3 compressed TIFF → particle analysis → save workflow, and exercises the original TIFF → ROI → measurement → save slice. Success ends with `VERIFY_ALL_OK`; artifacts are written to `verification/evidence/latest/`.

### Docker desktop CI

The repository also ships a `Dockerfile` and `compose.yaml` that build the full toolchain on top of an Xfce desktop image, following the pattern in the [Devin containerization tutorial](https://docs.devin.ai/use-cases/tutorials/containerization). The desktop runs inside the container and is reachable from a browser at `https://localhost:3001/` (self-signed certificate; bound to loopback only — do not expose it). Set `DESKTOP_PORT` to change the host port.

```sh
./docker/ci check
```

This builds the image, waits for the desktop health check, runs `./tools/verify.sh`, opens `ij-app` as a real X11 window, quits it with Ctrl+Q, and copies the verification evidence to `desktop-evidence/`. To use the app interactively, run `./docker/ci open` and open `https://localhost:3001/` in a browser. See the [Docker desktop CI runbook](docs/docker-desktop-ci.md) for per-test commands, GUI window inspection (`windows`, `key`, `click`, `screenshot`), and the optional live-edit compose overlay. `docker compose down` discards container state, so do not run `./docker/ci down` on an unrelated environment.

To compare processing time and peak process memory with ImageJ 1.54u, run `python3 tools/benchmark/compare.py --out-dir verification/benchmarks/manual`. The [benchmark guide](tools/benchmark/README.md) explains the workloads, output, and measurement boundaries.

For a shorter environment check:

```sh
cargo run -p ij-cli -- doctor
```

`ij-cli` is a verification tool, not a general ImageJ command-line replacement. Its current commands are `doctor`, `slice1`, and `parity-check`.

## Repository layout

| Path | Purpose |
| --- | --- |
| [`crates/ij-core/`](crates/ij-core/) | Pure image, ROI, measurement, and processing logic |
| [`crates/ij-io/`](crates/ij-io/) | Image codecs and sequence I/O |
| [`crates/ij-session/`](crates/ij-session/) | Documents, commands, results, and macro recording |
| [`crates/ij-app/`](crates/ij-app/) | Desktop application |
| [`crates/ij-bridge/`](crates/ij-bridge/) | Java oracle and plug-in process bridges |
| [`crates/ij-plugin-api/`](crates/ij-plugin-api/) | Typed Rust image plug-in interface |
| [`original_imagej/`](original_imagej/) | Read-only ImageJ reference source |
| [`tools/`](tools/) | Oracle, plug-in host, and verification scripts |

The [architecture notes](docs/architecture_rationale.md) explain the design. When contributing behavior changes, compare them with ImageJ 1.54u and run `./tools/verify.sh`. See [AGENTS.md](AGENTS.md) for repository rules, especially the read-only boundary around `original_imagej/`.

## Origin and licensing

ImageJ is a public-domain project developed at the US National Institutes of Health; see [`original_imagej/LICENSE.txt`](original_imagej/LICENSE.txt). The Rust crates declare `MIT OR Apache-2.0` in [`Cargo.toml`](Cargo.toml).
