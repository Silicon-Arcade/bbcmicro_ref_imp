# Contributing

This repository is the reference implementation for the book *BBC Micro
Expansion Set*, and that purpose limits the contributions it can accept.

## What this repository is for

This is the finished emulator: where the book two's twenty-one builds arrive, not
a snapshot of each step along the way. The book prints much of this code
verbatim, and what is here has to keep matching it. That constraint is the
point of the repository. It means most improvements, such as better
abstractions, different module boundaries or more idiomatic Rust, cannot be
accepted, even when they are genuine improvements. A reader holding the book
needs to find the code the book shows them.

The books in this series also do not expect every reader to end up with the
same emulator. The book considers different design choices in many places,
some explicitly and some by leaving the decision to you. This code is one
set of those choices, not the only right one.

## Taking the code further

Because this repository has to stay in step with the book, it is not the
place for the emulator to grow. That does not mean it has to stop growing.
If there is interest from the community in evolving the code, whether that
means new hardware, better abstractions or ideas I have not thought of, I
would be glad to set up a separate community repository where we can work
on it together, free of the book's constraints. If that appeals to you, open
an issue saying what you would like to work on. If enough people are
interested, I will create it.

A word on how the code gets written. For me, the fun of this project is in
working out exactly what the machine does, from the *Advanced User Guide* and
the chips' datasheets. If you plan to write your code by hand, great. If you
pair-program with an AI assistant (I do as well), that is great too. All I ask is that you understand what you are working on: what the hardware does, why the change is
designed the way it is, and what else it touches. If you could explain it to
someone else, that is the bar. You don't need every answer, though: if you
get stuck, we can work it out together in the Discussions on the
[Silicon Arcade GitHub](https://github.com/Silicon-Arcade). (As the Provenance
section below says, please mention when an AI assistant was involved, just so
we know what to double-check.)

Please also help keep the project clean-room. I have not read any other
emulator's source while writing this one, and I have been careful about the
provenance of third-party libraries too, so I'd ask the same of anything you
contribute.

What I would most love to see is people bringing their own understanding of
the Beeb or their own Rust skills, however newly learned. That is really what
these two books are aiming for: by the end of them, you should be in a good
position to build out further features yourself.

## What is welcome

**Issues, for anything.** Please open one for:

- a defect in the code: a wrong register bit, a program that behaves
  differently from a real Model B, a test that passes when it should not
- errata in the book: a wrong address, a listing that does not compile, a
  figure that contradicts the text
- a question about why something is the way it is
- a design preference you want to make the case for, even knowing it will
  not be merged

A good report names the file or the page, says what you expected, and says
what happened instead. For the machine's behavior, say how you know what the
real machine does (the *Advanced User Guide*, a datasheet, a real Model B),
and include the BASIC program or the steps that show it. A failing test is
worth more than a description of the problem.

I read everything that arrives, though replies may be slow.

## Pull requests

I am not taking pull requests that change the design, for the reason above.

I will take, and am grateful for:

- a fix for a genuine defect, with a test that fails before it and passes after
- a typo or a broken link
- a fix for anything that does not build, or does not pass
  `cargo test --workspace` or `cargo clippy --workspace --all-targets -- -D warnings`

The code is not run through `cargo fmt`: the listings are aligned by hand to
match the printed page, so please do not reformat files.

Keep a patch to one thing. A change I can read in a minute is far more likely
to land than a large one.

## Files that must not be included

Never add Acorn's ROMs (`OS120.ROM`, `BASIC2.ROM` or any other), games, disk
images or files extracted from them, even in a test. They belong to their
rights holders, and `.gitignore` keeps them out for that reason. Tests that
need the ROMs load them from `chip6502_bbc/roms/` at run time and skip when
they are absent.

## Provenance

This project is clean-room. The hardware's behavior comes from datasheets,
documentation and observable results, never from reading another emulator's
source. HostFS, which takes the place of the operating system's filing
system, follows the *Advanced User Guide* and the behavior a program can
observe, not the code of Acorn's ROMs. Please do not send code derived from
another emulator or from a disassembly of the ROMs, and please say if a
contribution was generated or substantially written by an AI assistant.
Neither is automatically disqualifying, but both change what has to be
verified before it can go in, and the provenance of this code is something
the book makes claims about.

## Licensing

Contributions are under the Apache License 2.0, like the rest of the code.
Section 5 of the license covers this, so there is nothing separate to sign.
