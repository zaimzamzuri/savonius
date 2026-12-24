# 17. A public release

2026-12-24

**Context.** The app is ready to be given to others. It holds keys and changes files, so people have to be able to see what it does, and to check that the file they download was made from that code.

**Decision.**

- The code is public under the AGPL-3.0. Whoever changes the app and gives it to others, also over a network, has to give them the changed code. *Settings > About* links to the code and lists the work of other people in it.
- Installers come only from GitHub Actions, built from a tag with Microsoft's compiler, with a checksum and a proof of origin. Building tools are named by their exact version.
- The installer has the same file name in every version, so that a link to the newest one never breaks.
- One line in PowerShell installs and updates. It compares the download with its published fingerprint and never closes an open app by itself.
- The name stands in `config/brand.json`, and `scripts/brand.mjs` writes it into the two files that cannot read it there. A new name costs a few minutes, not a search through the code.

**Alternatives.** A permissive licence would let others sell a closed version that spends the user's money without saying so. A certificate for signing costs money every year, so Windows warns for now, and the documents say what to do.

**Consequences.** A checksum beside a file proves that nothing was damaged on the way, not who made it. The proof of origin does: `gh attestation verify Savonius-setup.exe -R zaimzamzuri/savonius`.
