# Security policy

## Supported versions

Security fixes go into the newest release only. Please update before reporting.

## Reporting a vulnerability

Report vulnerabilities privately in the repository's **Security** tab under **Report a vulnerability**
or use <https://github.com/Project-Graphite/lattice/security/advisories/new>.
Don't open a public issue.

Include your Lattice version, Windows or Linux version, steps to reproduce the issue and what an
attacker could do. We aim to acknowledge your report, keep you informed and credit you in the release
notes if you wish.

## What Lattice protects

- **Permission requests.** Only programs running under your account can answer an agent's request.
  Lattice never answers automatically and flags potentially destructive commands.
- **Mods.** Mods run only with your permission. Any change to a mod's files requires your approval again.
- **Updates.** Lattice downloads updates only from this repository's releases over HTTPS. It uses an
  update only if its SHA-256 hash matches the one GitHub publishes. If the update fails to start,
  Lattice restores your previous version.
- **The pipe for Slate and Duet.** Only your Windows account can access this pipe. It requires a new
  token at each startup and rejects messages to agents from programs running inside an agent session.
- **Strata's token.** Windows Credential Manager or your Linux keyring stores the token with the
  address that accepted it. Lattice sends the token only to that address and never writes it to a
  file or log. Addresses outside this PC must use HTTPS.

## Not covered

Lattice and the agents, terminals and mods inside it run with your permissions. Any program already
running under your account has the same access. Report issues in an agent, Windows, Linux or a web
page to its provider. Please also tell us if Lattice makes the issue worse.
