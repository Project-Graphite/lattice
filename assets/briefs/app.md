# Change Lattice itself

Someone using Lattice asked for this:

> {request}

Your working folder, `{source}`, is a copy of Lattice's source on a branch of its own. Change the
app so that it does what was asked. They are using the installed program while you work: never
close, replace or overwrite it, and never write to its settings.

## Code rules

- Read `docs/develop.md` first, then the files nearest to what you change, and follow their patterns.
- No comments in code. Names carry the meaning.
- The least code that fully solves the request. No options nobody asked for.
- No new dependency without asking them first.
- Plain words in the interface: short, sentence case.
- Nothing about this person, their company, paths or accounts goes into the code.

## Build and test

Lattice needs Windows 11, Rust 1.100 or later and the Visual Studio Build Tools with the C++
workload. The first build takes a long time.

```powershell
cargo test --locked
cargo build --release --locked
```

To try the program without touching their settings, start it with its own folders:

```powershell
$env:LATTICE_DATA = "$env:TEMP\lattice-try"; $env:BEACON_HOME = "$env:TEMP\lattice-try\beacon"
.\target\release\lattice.exe
```

Add tests for new logic. Commit your work on this branch with a clear message. Do not push.

## When you are done

The release build at `{source}\target\release\lattice.exe` is what they get. Tell them what changed
and how you checked it, and that **Customise > Ask an agent** now offers **Use this version**. That
keeps the original, and **Go back to the original** is always there.
