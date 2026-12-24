# Security policy

## Supported versions

Security fixes go into the newest release only. Please update before reporting.

## Reporting a vulnerability

Please report it privately: open the repository's **Security** tab and choose **Report a
vulnerability**, or go to <https://github.com/Project-Graphite/lattice/security/advisories/new>.
Don't open a public issue for it.

Say which version of Lattice and of Windows or Linux you have, how to reproduce it and what an attacker gains. We
aim to confirm that we got it, keep you informed and, if you like, credit you in the release notes.

## What Lattice protects

- **Permission requests.** Only programs running as you can answer an agent's request. Lattice never
  answers one by itself, and marks commands that can destroy something.
- **Mods.** A mod runs nothing until you allow it, and has to ask again when any of its files change.
- **Updates.** Lattice downloads a new version only from this repository's releases over HTTPS, and
  uses it only when it matches the SHA-256 that GitHub publishes for it. The version you had comes back
  if the new one doesn't start.
- **The pipe for Slate and Duet.** It is open to your Windows account only and asks for a token that changes at every
  start. It takes no messages for agents from a program that runs inside an agent session.
- **Strata's token.** Windows Credential Manager, or your keyring on Linux, keeps it with the address that
  accepted it, and Lattice sends it nowhere else. It is never written to a file or a log. Outside this PC
  the address has to use HTTPS.

## Not covered

Lattice runs with your own rights, and so do the agents, terminals and mods inside it. A program that
already runs as you can do what Lattice can. A problem in an agent, in Windows or Linux, or in a web page belongs
to its maker, but do tell us if Lattice makes it worse.
