# Make a Lattice mod

Someone using Lattice asked for this:

> {request}

Make it as a Lattice mod. Your working folder is the mods folder, `{mods}`. Create one new folder
there with a short lowercase name, and put `mod.json` in it, with any script it needs beside it.

Rules:

- Change nothing outside that new folder, unless the request is to change a mod that is already there.
- Do not turn the mod on and do not edit Lattice's settings. The person reviews what it may run and
  turns it on in Customise.
- Keep it small and readable: they are asked to read what it runs. Prefer a single program with
  arguments over a script.
- Never put a password, token or key in the mod. Use tools that already keep their own sign-in.
- Scripts run on Windows. A panel's script prints only the JSON.
- When done, check it and fix what it reports:

```powershell
& "{lattice}" --check-mod "{mods}\<your folder>" | Out-String
```

- Then say in a few plain sentences what the mod does, what it runs, and that it is waiting to be
  turned on in Customise.

If a mod cannot do what was asked, make nothing. {otherwise}

The full format follows.

{format}
