# CI and releases

Full checks run automatically only for version tags, such as `v2.1.0` or `v2.1.1`.
They run formatting and browser-helper tests once, then Clippy, Rust tests, and
a UI-preview smoke check on Windows x64, Linux x64, and macOS ARM64. Ordinary
commits and pull requests do not start this workflow. Major, minor, patch, and
prerelease version tags all run checks. Use **Run workflow** to explicitly
request checks at any other time.

## New release

1. Merge the release changes, including the intended `Cargo.toml` version.
2. Create and push the matching version tag, for example `v2.1.1`.
3. The release workflow resolves that tag to one commit, tests the browser helper,
   and builds and smoke-checks all three optimized desktop packages. It does not
   compile a second development/test profile; full Rust checks belong to the
   version-tag check workflow.
4. After all builds succeed, it creates a draft release, uploads the desktop
   archives, Windows NSIS setup EXE, and browser-helper ZIP, and updates checksums
   for every download. Windows installs, upgrades and uninstall are smoke-tested
   using isolated test-only registry keys and shortcuts.
5. Only after those steps succeed does it publish the release. Tags with a
   prerelease suffix, such as `v2.1.1-rc.1`, create prereleases.

Check in version-specific release notes at `.github/releases/v2.1.1.md` before
tagging. The workflow uses those notes when creating the draft, including any
platform testing status; otherwise it generates notes from GitHub history.

Desktop binaries, bundled documentation, and both copies of the browser helper
come from the resolved tag commit. Packaging scripts come from the workflow
commit so a manual rebuild can use corrected packaging tools for an older tag.
The standalone helper ZIP has `manifest.json` at its root for store upload.

## Manual rebuild

Run **Build release packages** from the desired workflow branch, enter an existing
version tag, and leave **Publish** unchecked to keep a new release as a draft.
Select **Publish** to publish it after successful uploads. Rebuilding an existing
release preserves its current publication status unless publication is selected.
To repair one platform without recompiling successful platforms, select that
**Platform** and provide the previous **reuse_run_id**. The workflow verifies the
previous run built the same tag commit, reuses its successful package artifacts,
and requires all three platform archives before publishing. Compiled release
dependencies are cached even when a later packaging step fails.
Rebuilds of an already public release replace its assets in place; GitHub asset
uploads are not atomic. Use a new version tag for normal releases.

Runs for the same tag are serialized, so their uploads and checksum updates cannot
overlap. A failed build uploads nothing to the release. A failed upload leaves a
new release as a draft; rerun the failed jobs to finish it. Publishing or editing a
release in the GitHub UI does not start builds; pushing a version tag or manually
dispatching the workflow does.

## Windows installer without a Rust rebuild

Run **Add Windows installer to existing release**, entering a tag such as
`v2.1.0`. It checks the published Windows ZIP against its SHA-256 and verifies
`VERSION.txt` against the tag commit, then uses the pinned open-source NSIS
compiler to build setup. It tests install/upgrade/uninstall, attaches the EXE,
and refreshes checksums. No Rust compiler or Unix build is involved.

For a local build from an already staged Windows package:

```sh
node scripts/build-windows-installer.mjs v2.1.0 dist/trackpad-cad-v2.1.0-windows-x64 dist
```

The compiler is downloaded into `.tools/nsis` and verified against a pinned
SHA-256. `NSIS_MAKENSIS` can instead point to a locally installed open-source
NSIS compiler. Installers run per user, use Modern UI, register an uninstaller,
and offer optional desktop and login-startup shortcuts. Uninstall removes only
the installed manifest's files, leaving preferences and unrelated files intact.
