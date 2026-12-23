# The App Store's signing keys

The store installs only what a key the system trusts has signed: the
catalogue of a repository and every package in it (Ed25519 over the file's
SHA-512; see `desktop/pkg/src/sign.rs`). A system trusts

* every key in its registry under
  `HKLM\SOFTWARE\OpOS\Store\TrustedKeys` (one REG_SZ value per key: the
  value's name says whose key it is, its data is the public key as 64 hex
  digits), and
* the release key built in from `release.pub` in this folder, when that
  file holds one.

## The files here

| File | What it is |
| --- | --- |
| `TEST-KEY-NOT-SECRET.seed` | The **test** key's private half. It is in this public repository on purpose, so the tests can sign their own repositories; that makes it worthless as a secret. |
| `test.pub` | The test key's public half. Only test images trust it: the GUI test adds it to the registry of the system it tests (`reg set`), for that run. No image OpOS builds trusts it. |
| `release.pub` | The **release** key's public half: empty (comments only) until the store's owner makes the key. |

## Making the release key

The private half of the release key must never be in this repository, or
on a machine that builds or tests OpOS, if it can be helped. On a machine of
your own, offline if you can:

```powershell
cargo xtask store-key new D:\keys\opos-store-release.seed
```

This refuses a path inside the repository and a file that exists. It
writes the private half (32 random bytes from the host's RtlGenRandom, in
hex) to that file and prints the public half. Keep the file secret and
backed up: whoever has it can sign apps every OpOS system installs.

Then put the printed line (64 hex digits) in `release.pub`, below its
comments, and commit that file. Every build from then on trusts the key.
`cargo test -p opos-pkg` has a check (`the_test_key`) that says the file
holds no key yet; remove that assertion in the same commit.

A system already running can be made to trust a key without a rebuild:

```
reg set HKLM\SOFTWARE\OpOS\Store\TrustedKeys OpOS-release <64 hex digits>
```

(in the kernel shell; any registry editor does the same).

## Publishing a repository

A repository is a folder: put it on an HTTP server, a disk or a USB stick.

```powershell
cargo xtask store-pack path\to\app-folder repo\MyApp-1.0.zip
cargo xtask store-sign repo D:\keys\opos-store-release.seed --name "My apps"
```

`store-pack` checks the folder's `opos-package.txt` (see
`desktop/pkg/src/manifest.rs` for its keys) and writes the package;
`store-sign` signs every package in the folder (`<file>.sig`) and writes the
catalogue from their manifests (`catalog.txt`, `catalog.sig`).

The catalogue carries the repository's **name** and a **serial number**.
A system remembers both for each repository it has loaded, and refuses a
catalogue with a lower serial (an old one replayed to hide updates), a
different one with the same serial, or one with another name:

* `--name NAME` is needed the first time (1 to 64 letters, digits, spaces,
  `.`, `-` and `_`); later the folder's `catalog.txt` says it. Give every
  repository a name of its own: that is what keeps two repositories signed
  with one key apart.
* `--serial N` is optional. By default the serial is the time in seconds
  since 1970, or one more than the folder's last catalogue's when that is
  higher. `store-sign` refuses a serial that does not rise, so keep
  `catalog.txt` in the folder; without it only the clock keeps the serials
  rising.
* **To go back** to older content on purpose, put the older packages in
  the folder and sign it again: old content, higher serial. (Systems then
  offer the older version to those who have not installed the app; a newer
  one installed stays unless `oppkg /force install` replaces it.)
* Should a repository's serials ever have to start again (its serial jumped
  to the highest there is, or its name must change), publish it at a new
  URL. On a single system, deleting `HKLM\SOFTWARE\OpOS\Store\Catalogues`
  makes it forget what it has seen, and with it this protection.

Point a
system at it with `HKLM\SOFTWARE\OpOS\Store`, value `Repository`
(`http://host/path/` or `file:E:\repo`), or `store.exe /repo URL`,
`oppkg /repo URL list`.

Plain HTTP is enough for now because every byte is checked against the
signatures before anything is installed; HTTPS comes with TLS (Phase 11).
