# BBC Micro Expansion Set — Reference Implementation

This repository is the finished BBC Micro Model B emulator from *BBC Micro
Expansion Set*, written in safe Rust and built on the 6502 core from *6502
Construction Set*. It includes the code that book two's twenty-one builds arrive at, 
as well as the code that book one's thirty builds created. It is shared so you can read 
it beside the book and compare it with your own.

With your own copies of Acorn's OS 1.20 and BASIC II ROMs, it boots to the
BBC BASIC prompt, runs BASIC programs and the games on disks you own, draws
all eight screen modes, plays sound through its model of the SN76489, and
draws *Elite*'s split screen.

This is independent work, not affiliated with or endorsed by the BBC or
Acorn; see [Trademarks and independence](#trademarks-and-independence). The
code is licensed under Apache 2.0; see [License](#license) for the AI-use
request and what the license does not cover.

## What is the BBC Micro Expansion Set?

*BBC Micro Expansion Set* is the second book in the Silicon Arcade series.
*6502 Construction Set* builds a 6502 processor; this book builds the
machine around it: the memory map, the System VIA and its interrupts, the
keyboard matrix, the CRTC and the Video ULA, teletext and the bitmap modes,
the sound chip, and HostFS, a filing system that serves the BBC's files from
a folder on your computer. It finishes with a capstone project: *Elite*'s
display, which changes screen mode partway down the picture.

As in Book 1, the emulator is just the vehicle. The goal is to learn how systems
software is designed, tested and trusted, how computers and their operating systems 
are architected and how to work with an AI assistant on something hard without handing 
over the parts you need to understand yourself. After completing this journey you should
be in a good position to implement any other computer from that period.

- Free chapters: [silicon-arcade.com](https://silicon-arcade.com/?utm_source=github&utm_medium=readme&utm_campaign=bbc_reference_implementation)
- Buy the paperback: https://www.amazon.com/dp/B0HVSQ6JY8
- Buy the eBook (DRM-free PDF and EPUB): https://leanpub.com/bbcmicroexpansionset
- Code, the debugger and the book's documentation repository: https://github.com/Silicon-Arcade

## What this is, and why I am sharing it

The book sets a large goal, to build a working Model B emulator, leaving the
route and many of the design decisions to you. This repository is one such
destination: the emulator you build if you follow the book's guidance
throughout. Your version may well differ, and it should where you decided
differently. Treat this as a fork point, not a model to copy.

If you only want the finished emulator, it is all here to read and run. If
you are working through the book, it shows the whole solution in one piece:
how the bus, the System VIA and the renderers fit together, and how the
interim listings in the early builds turn into the finished files.

The tests are the fastest way into the code. `chip6502_bbc/src/tests_unit.rs`
tests each part on its own; `tests_functional.rs` boots the whole machine
from the real ROMs and checks what it does. If you are here to understand
the emulator rather than to build one, start there rather than with
`bbc_micro.rs`.

## BBC Model B Compatibility

The emulator is compatible with the Model B: it
runs the Model B's own operating system, BASIC and games unmodified, because
it responds to every address a program reads or writes the way a Model B does.
How each part manages that is a choice the book calls **fidelity**, made
once per device. Chapter 1, in *The Hardware Emulation Architectural Model*,
sets out three options:

- **Model the chip.** A struct holds the chip's state, a `read`/`write`
  pair carries every side effect of an access, and a `tick` advances it by
  clock cycles, so software drives the model the way it drove the silicon.
  This is the default, used for the System VIA, the CRTC, the Video ULA,
  the SAA5050, the keyboard matrix and the SN76489.
- **Implement the call, and skip the chip.** A program that calls the
  operating system depends on the call's result, not on the chip behind it.
  Storage works this way: HostFS answers the filing-system calls from a
  folder on your computer, so the machine needs no disk drive.
- **Stub it.** Nothing is built, but the address still answers, with the
  value that means *inactive* for that device. The 8271 floppy controller,
  the serial and cassette chips, Econet, the ADC, the printer port, the
  User VIA and the Tube are stubs.

Chapter 5, *The Method and the Map*, lists the choice made for every
device.

The storage choice is the one you will notice. Software that goes through
the filing system runs, and software that drives the floppy controller
directly does not. With no drive to put a disk in, `*MOUNT` changes disks:

- `*MOUNT` on its own lists the "disks": the folders inside
  `chip6502_bbc/hostfs/`.
- `*MOUNT GAME` makes the folder `GAME` the current disk, as though you had
  put that disk in the drive. It closes any open files and sets `*DIR` and
  `*LIB` back to `$`.

[Disks and HostFS](#disks-and-hostfs), below, shows how to turn a disk image
you own into one of these folders.

## The workspace

| Crate | What it is | Book |
|---|---|---|
| `chip6502_core` | The 6502 processor, its buses, the disassembler and the tests | Book 1 |
| `chip6502_core_app` | An egui window running Book 1's monitor program | Book 1, Build 29 |
| `chip6502_harness` | A terminal harness for raw 6502 images, used for Microchess | Book 1, Build 30 |
| `chip6502_bbc` | The machine: bus, SHEILA, System VIA, CRTC, Video ULA, renderers, keyboard, sound chip and HostFS | Book 2 |
| `chip6502_bbc_app` | The window: the picture, the keys, the sound output and the panels | Book 2 |
| `chip6502_bbc_ssd_extract` | Unpacks `.ssd` and `.dsd` disk images into a HostFS folder | Book 2, Build 13 |

The Book 1 crates are here because `chip6502_bbc` is built on
`chip6502_core`. Book 1's own reference implementation, whose README covers
the conformance suites and Microchess, is at
[github.com/Silicon-Arcade](https://github.com/Silicon-Arcade).

## Requirements

- Rust 1.85 or newer (the workspace uses edition 2024; it was tested with 1.95).
- A desktop with OpenGL for the two windowed apps, and an audio output
  device for sound.
- Your own copies of `OS120.ROM` (MOS 1.20) and `BASIC2.ROM` (BBC BASIC II).

## You supply the ROMs

Acorn's ROMs are not part of this repository and are not licensed by it.
Build 2 explains what the files are and where they go: copy both into
`chip6502_bbc/roms/`. `.gitignore` keeps everything in that folder out of
the repository except `HOSTFS.ROM`, which is this project's own (Build 15).

| File | What it is | Size | Where it comes from |
|---|---|---|---|
| `OS120.ROM` | MOS 1.20, the BBC's operating system | 16,384 bytes | You supply it |
| `BASIC2.ROM` | BBC BASIC II | 16,384 bytes | You supply it |
| `HOSTFS.ROM` | The HostFS banner ROM | 16,384 bytes | In the repository, and built into the program |

The names must match exactly, capitals included. `HOSTFS.ROM` is compiled
into the program, so a `roms` folder you set up yourself needs only the
other two.

When it starts, the app looks for a folder holding `roms/`, and uses that
folder as its home. It then reads `roms/OS120.ROM` and `roms/BASIC2.ROM`
from there. It tries three places, in this order, and takes the
first that has a `roms` folder:

1. **`CHIP6502_HOME`.** If this environment variable is set, the app uses
   the folder it names and no other. A folder with no `roms` in it is an
   error, not a reason to try the next place. Use this to keep your ROMs
   and disks outside the checkout.
2. **Beside the program.** A `roms` folder next to the executable, for
   example `target/release/roms/`. Use this when you copy the built program
   somewhere else to run it.
3. **The checkout.** `chip6502_bbc/roms/` in the checkout the program was
   built from. This is the default, and needs no setup beyond copying the
   ROMs there.

If none of them has a `roms` folder, the app lists the places it looked.
The `hostfs` folder that serves the BBC's files is found in the same home,
and is created if it is missing. The tests ignore all of this: they always
read the ROMs from `chip6502_bbc/roms/`.

## Building and running

```sh
cargo test --workspace
```

runs every crate's tests. With the ROMs in place, 484 pass and 8 are
ignored. The ignored tests need files this repository does not ship (disk
images you extract yourself, and Klaus Dormann's suites and Microchess for
the Book 1 crates), or write files for you to inspect, such as a WAV
capture of the sound chip. Without the ROMs, the tests that boot the
machine print `skipped: no ROMs` and pass without checking anything, so put
the ROMs in place before trusting a green run. `-p` runs one crate's tests,
for example `cargo test -p chip6502_bbc`.

```sh
cargo run --release -p chip6502_bbc_app
```

opens the emulator, which boots to the BBC BASIC prompt. Type as you would
on the BBC: your keyboard's keys are mapped onto the BBC's matrix, with
Arrow Right standing in for CTRL and Alt for CAPS LOCK (Build 6 explains
why). F12 is BREAK, and F11 prints the Mode 7 screen as text to the
console.

## Disks and HostFS

The machine has no disk drive. HostFS answers the operating system's file
calls from `chip6502_bbc/hostfs/` on your computer instead (Builds 9 to 14).
A few BASIC programs of my own come with the repository, and `*CAT`
lists them:

| Program | What it does | Book |
|---|---|---|
| `FRACTAL` | A Mandelbrot explorer, with a crosshair for zooming in | Build 9 |
| `RAGTIME` | Plays Scott Joplin's *The Entertainer* in three voices | Build 18 |
| `MKROM` | Assembles the HostFS banner ROM with BBC BASIC's assembler, and saves it as `HOSTFS` | Build 15 |
| `COVER1`, `COVER2` | The covers of Books 1 and 2, redrawn in Mode 7 | Build 8 |

`CHAIN "FRACTAL"` runs one.

To use a disk image you own, unpack it into a folder of its own:

```sh
cargo run -p chip6502_bbc_ssd_extract -- game.ssd chip6502_bbc/hostfs/game
```

Each folder directly under `hostfs/` is a disk. At the BBC prompt:

```text
*MOUNT
*MOUNT GAME
*CAT
*EXEC !BOOT
```

`*MOUNT` on its own lists the disks, in capitals. `*MOUNT GAME` makes the
`game` folder the current disk; the name matches the folder's exactly, or
else ignoring case, and a name with `..`, `/` or `\` in it is refused with
`Invalid mount`. Mounting closes every open file and puts `*DIR` and `*LIB`
back to `$`. `*CAT` then lists that disk's files, and `*EXEC !BOOT` runs
its boot file. Games and disk images belong to their
authors: `.gitignore` keeps every folder under `hostfs/`, and every `.ssd`,
`.dsd` and `.zip`, out of the repository.

## Architectural overview

Appendix B of the book, *Architectural Overview of the BBC Emulator*, walks
through the design: what each file holds, how the hardware's blocks map onto
the code, and what is not modeled. The diagram below summarizes it, and
Chapter 5, *The Method and the Map*, explains it.

![Component diagram](images/ch5-bbc-overview.png)

## Where each module comes from

| Module (`chip6502_bbc/src`) | What it holds | Introduced in |
|---|---|---|
| `lib.rs` | The module list, the re-exports and the lint settings | Build 1 |
| `bbc_micro.rs` | `BbcMicro`: the processor, the bus and the PC traps HostFS uses | Build 2 |
| `bbc_bus.rs` | `BbcBus`: the memory map, the screen's geometry and the SHEILA log | Build 2 |
| `sheila.rs` | Reads and writes at `$FE00`–`$FEFF`, and the stubs | Build 2 |
| `system_via.rs` | `SystemVia`: ports, timers, interrupt flags and IC32 | Build 3 |
| `crtc.rs` | `Crtc`: the eighteen registers | Build 5 |
| `video_ula.rs` | `VideoUla`: the control register and the palette | Build 5 |
| `video_mode7.rs` | The teletext renderer and its attributes | Build 5 (attributes: Build 8) |
| `keyboard.rs` | `Keyboard`: the matrix | Build 6 |
| `mode7_dump.rs` | The Mode 7 screen as text | Build 7 |
| `hostfs.rs` | `HostFs`: the root folder, open files and errors | Build 9 |
| `hostfs_osfile.rs` | `OSFILE`: load, save and read information | Build 9 |
| `hostfs_error.rs` | `HostFsError` | Build 9 |
| `hostfs_channel.rs` | The channel table for the files `OSFIND` opens | Build 10 |
| `hostfs_oscli.rs` | The star commands HostFS handles | Build 11 |
| `hostfs_osgbpb.rs` | `OSGBPB`: the directory listing and block transfers | Build 11 (transfers: Build 14) |
| `video_modes_bitmap.rs` | The bitmap renderers and the cursor | Build 16 |
| `video_palette.rs` | The actual colors, flashing and the palette builders | Build 17 |
| `sound_sn76489.rs` | `Sn76489`: three tone channels and noise | Build 18 |
| `video_mode_change_log.rs` | The record of a frame's mode and palette changes | Build 21 |

| Module (`chip6502_bbc_app/src`) | What it holds | Introduced in |
|---|---|---|
| `main.rs` | `AppState`, the window's `update` and the ROM loading | Build 1 (machine: Build 2) |
| `main_helpers.rs` | The work `update` does each frame, as methods on `AppState` | Build 2 |
| `home.rs` | Finding the folder that holds `roms` and `hostfs` | Build 2 |
| `keyboard_egui.rs` | Your keyboard mapped onto the BBC's matrix | Build 6 |
| `sound.rs` | `AudioOutput`: the audio stream and its ring buffer | Build 18 |

The crate documentation (`cargo doc --open`) carries the same map.

## Where this code came from

This repository was built by an AI assistant, to prove that the book works.
It is a **clean-room build**: the assistant worked from the finished
chapters and nothing else, with no access to my own emulator, which stays
private, or to any other emulator's source. If the chapters alone are
enough to arrive at a working Model B, the book does what it sets out to
do, and a companion repository should be what following the book actually
produces. I then reviewed, corrected and edited the code for publication.
Where a printed listing needed a correction to compile, to pass its own
tests or to meet the lint gates, the book was corrected too, so the code
here follows the listings as printed. Book 1's reference implementation was
built and tested the same way; its README covers the method in more depth,
including the independent builds and how they were compared: see [Where
this code came
from](https://github.com/Silicon-Arcade/reference_implementation#where-this-code-came-from).

### What was verified

By December 2026 the book had been through multiple clean-room runs: modeling a
junior developer who had read Book 1 and also an experienced Rust developer. I also ran multiple
different validations against Build 21's *Elite* design as well as Build 18s sound design. In the three
December runs, every build was completed from the chapters, with Build 21
written from its design and exit criteria, since the book does not print
that code. The tests booted the machine with the real ROMs and checked it headless, from the BASIC
prompt through HostFS and the banner ROM to games running from disks.

The final run is the one this repository comes from. It finished all
twenty-one builds with every gate passing: `cargo test --workspace`,
`cargo clippy -- -D warnings` and `cargo doc` with warnings denied. It
needed no BBC or 6502 fact the two books do not give, and it found no
license among the 466 crates the build pulls in that this project does not
allow. The defects it found in the printed listings were corrected in the
book before publication.

### Where the code goes beyond the books listings

A few things here are not printed in the book:

- **Four trace probes.** Build 7's table of trace targets marks the OSBYTE
  probe (`bbc::os::osbyte`), the PC sampler (`bbc::cpu::pc`), the ROM-load
  messages (`bbc::cpu::rom`) and the home-folder message
  (`bbc::lifecycle`) as coming from the reference implementation rather
  than from a build. They are in `BbcMicro::step`, `BbcMicro::new` and
  `AppState::new`.
- **`*/` runs a file.** `*/NAME` is short for `*RUN NAME`, and HostFS
  handles it, except `*/!BOOT`, which SHIFT+BREAK issues, and which is
  left for the operating system because `!BOOT` is usually a text file for
  `*EXEC`.
- **Keys cannot click buttons.** Unless a text field has the keyboard, the
  app takes the focus away from any button TAB has given it, so SPACE or
  RETURN, typed for the BBC, does not press that button as well.
- **More tests.** Some tests check behavior the book describes but does
  not print a test for. They are in the same files as the book's tests.

## Questions and feedback

If you find an error, or would have designed something differently, please
open an Issue. Errata for the book are welcome in the same place. I read
everything that arrives, though replies may be slow.

On pull requests: this code has to keep matching the printed listings, so I
am not taking changes to the design. An Issue is the better place for that
discussion. Genuine defects are the exception, and I would far rather hear
about those than not.

If you would like to take the emulator further than the book does, I would
be glad to set up a separate community repository where we can build on it
together; open an Issue to say you are interested. Questions and ideas are
also welcome in the Discussions on the
[Silicon Arcade GitHub](https://github.com/Silicon-Arcade).
[CONTRIBUTING.md](CONTRIBUTING.md) sets all of this out in full, including
how I hope we can work together.

## Additional resources

The book's Appendix C lists every reference it uses. Two are worth having
beside you while reading the code:

- **John Coll.** *The BBC Microcomputer User Guide.* BBC Publications,
  1982. BBC BASIC, the star commands and the screen modes, as a user sees
  them.
- **Andrew Bray, Adrian Dickens and Mark Holmes.** *The Advanced User Guide
  for the BBC Microcomputer.* Cambridge Microcomputer Centre, 1983. The
  operating system's calls, vectors and hardware registers, and the source
  for HostFS's behavior.

### Datasheets

The chips' own documentation, which the book cites for register and bit
layouts:

- **Rockwell.** *R6522 Versatile Interface Adapter datasheet.* The System
  VIA: ports, timers and interrupt flags.
- **Motorola.** *MC6845 CRT Controller datasheet.* The CRTC's registers.
- **Mullard.** *SAA5050 Teletext Character Generator datasheet*, July 1982.
  Mode 7's characters and control codes.
- **Texas Instruments.** *SN76489 datasheet.* The sound chip.

### Community

- [StarDot](https://stardot.org.uk/forums/), the community for Acorn's
  machines, the BBC Micro among them.
- [6502.org](https://6502.org/), for the processor.

### Learning Rust

- **Steve Klabnik and Carol Nichols.** [*The Rust Programming Language*](https://doc.rust-lang.org/book/)
  ("the Rust book"). Free online.
- [*Rust by Example*](https://doc.rust-lang.org/rust-by-example/). Free online.
- **Jim Blandy, Jason Orendorff and Leonora F. S. Tindall.** *Programming
  Rust*, 2nd edition. O'Reilly, 2021.
- The [Rust community](https://www.rust-lang.org/community), including the
  [Rust Users Forum](https://users.rust-lang.org/) for questions from people
  learning the language.
- **cpal**, **ringbuf** and **tracing**: their documentation on
  [docs.rs](https://docs.rs/), for the audio output and the trace probes.
- **egui.** [egui.rs](https://www.egui.rs/) and the
  [API documentation](https://docs.rs/egui), for the app's user interface.

## Trademarks and independence

This repository, the emulator it holds and the books it accompanies are
independent work. They are not affiliated with, authorized by, endorsed by,
or connected to the British Broadcasting Corporation, Acorn Computers, or
their successors in title.

Product and company names used here are the trademarks or registered
trademarks of their respective owners. Among them are BBC and BBC Micro,
Acorn and Acornsoft; MOS Technology, Rockwell, Motorola, Mullard and Texas
Instruments; Rust; and *Elite* and any other games we happen to reference. They appear here editorially, to identify
the machines, chips and software described. No claim is made to any of
them, and this repository is not affiliated with, authorized by, or
endorsed by any of their owners.

No proprietary ROM images or commercial software are distributed with this
repository. The emulator runs the Acorn operating system and BASIC ROMs you
supply yourself; the HostFS ROM it also uses is built by this project.
Obtaining those ROMs, and the right to use them, is your responsibility.

*Elite* was written by Ian Bell and David Braben and published by
Acornsoft in 1984. Build 21 works from Elite-A, Angus Duggan's 1997
extension of it. Rights in the game and in that extension belong to their
respective authors and rights holders. Neither is distributed with this
repository.

## License

The code is licensed under the [Apache License 2.0](LICENSE), so you are
free to read it, run it, change it and build on it, in your own projects or
commercial ones. Separately, I ask that this repository not be used to
train, fine-tune, evaluate or benchmark AI or machine-learning models
without prior written permission; see [AI_POLICY.md](AI_POLICY.md).

The books themselves, including their text, figures and listings as
published, are not covered by this license; all rights are reserved.
[NOTICE](NOTICE) lists what is included that is not original code, and
what is deliberately left out.
