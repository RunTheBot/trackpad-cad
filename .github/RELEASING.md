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

## Extension-only releases

The **Release browser extension** workflow uses one Ubuntu runner, Node and
Python's standard library. It does not install npm dependencies or compile Rust.
It runs helper tests, mock Chrome API tests and packaging tests, checks the tag
against `extension/manifest.json`, and verifies icon dimensions and referenced
files. The ZIP includes only referenced files, with `manifest.json` at the root.

1. Bump `extension/manifest.json` to a Chrome-compatible numeric version.
2. Commit and push, then create and push a matching tag, e.g.:

   ```sh
   git tag extension-v2.0.5
   git push origin extension-v2.0.5
   ```

3. The workflow publishes a GitHub release with the helper ZIP and SHA-256 file.
   It does not change the repository's latest desktop release.
4. Once Chrome publishing is enabled below, the same verified ZIP is uploaded
   to the existing listing and submitted for normal Google review. A successful
   CI submission does not mean the version is already public.

Tags starting with `extension-v` do not match the native workflows' `v*` trigger.
Ordinary pushes still do not start the expensive native checks. For a retry,
use **Run workflow**, enter an existing extension tag, and choose **Publish**
and/or **Publish store**. New manual GitHub releases stay drafts by default.
Re-uploading a version already in the store may be rejected; check the developer
dashboard before rerunning the store job. Never move a published release tag.

### Chrome Web Store setup (once)

Existing listing: [TrackPad CAD](https://chromewebstore.google.com/detail/djnepmpajpmapmcnahibaiigcgdlbida).

The listing ID is configured as repository variable `CWS_EXTENSION_ID`.
Add these in **Repository Settings → Secrets and variables → Actions**:

| Type | Name | Value |
| --- | --- | --- |
| Variable | `CWS_PUBLISHER_ID` | Publisher → Settings in the Web Store dashboard |
| Secret | `CWS_CLIENT_ID` | Google OAuth client ID |
| Secret | `CWS_CLIENT_SECRET` | Google OAuth client secret |
| Secret | `CWS_REFRESH_TOKEN` | Refresh token authorized by the listing owner |
| Variable | `CHROME_WEB_STORE_ENABLED` | `true` to submit automatically on extension tags |

Follow [Google's OAuth setup](https://developer.chrome.com/docs/webstore/using-api/):
enable the Chrome Web Store API in a Google Cloud project, configure its OAuth
consent screen, create a Web application OAuth client with redirect URI
`https://developers.google.com/oauthplayground`, then use the Playground with
**your own OAuth credentials** and scope
`https://www.googleapis.com/auth/chromewebstore` to authorize the publisher
account and obtain a refresh token. Keep credentials out of Git and chat.
OAuth projects in Testing can issue [short-lived refresh tokens](https://developers.google.com/identity/protocols/oauth2#expiration); configure the
consent screen for production before relying on unattended releases.

The publisher account needs 2-step verification and access to the existing
listing. The API cannot create the initial listing. Use the Publisher ID,
not the OAuth client ID, for `CWS_PUBLISHER_ID`. Store release versions must
increase over the currently uploaded/published version.

For interactive secret entry without putting values in shell history:

```sh
gh secret set CWS_CLIENT_ID
gh secret set CWS_CLIENT_SECRET
gh secret set CWS_REFRESH_TOKEN
gh variable set CWS_PUBLISHER_ID --body YOUR_PUBLISHER_ID
gh variable set CHROME_WEB_STORE_ENABLED --body true
```

Leave `CHROME_WEB_STORE_ENABLED` unset until credentials are ready. GitHub ZIP
releases work independently. A store submission failure does not remove the
GitHub release; rerun only the failed job after correcting its credentials.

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

## Optional Windows MSIX packaging


Run **Add Windows MSIX to existing release**, entering a stable tag such as
`v2.1.0`. It checks the published Windows ZIP against its SHA-256 and verifies
`VERSION.txt` against the tag commit, builds and verifies a signed MSIX, attaches
it to the release, and refreshes checksums without compiling Rust.

Configure these GitHub Actions settings before releasing:

| Type | Name | Value |
| --- | --- | --- |
| Secret | `MSIX_CERTIFICATE_BASE64` | Base64-encoded code-signing PFX, including its private key |
| Secret | `MSIX_CERTIFICATE_PASSWORD` | Password for that PFX |
| Variable | `MSIX_PUBLISHER` | Exact certificate subject, including all distinguished-name fields; default `CN=RunTheBot` |

Use a certificate trusted by the target Windows devices. The optional MSIX workflow requires
signing, timestamp the signature, and verify its trust with SignTool before
uploading. Missing credentials or an untrusted signature fail the build. The
private PFX is staged temporarily and removed even if packaging or signing fails.
Never commit certificates or put passwords in command-line examples.

For a local build from an already staged Windows package, install the Windows SDK
(including MakeAppx and SignTool), then run:

```sh
node scripts/build-windows-msix.mjs v2.1.0 dist/trackpad-cad-v2.1.0-windows-x64 dist
node --test tests/windows-msix.test.mjs tests/windows-archive.test.mjs
```

Without signing environment variables, this creates an **unsigned development
artifact**; sign it with a trusted certificate before installation. Pass
`--require-signed` to enforce release signing locally. `MSIX_MAKEAPPX` and
`MSIX_SIGNTOOL` can override automatic discovery of the newest installed x64 SDK.
Output files are never overwritten; use a fresh output directory for retries.

The stable identity is `RunTheBot.TrackPadCAD`, application ID `TrackPadCAD`,
x64 architecture, with full-trust desktop execution. Keep the identity and
publisher unchanged across upgrades. A stable `v2.1.0` maps to `2.1.0.0`;
components must be at most 65535 and the major version must be positive.
Prerelease tags are rejected to avoid mapping distinct releases to the same
Windows package version. Use a higher stable version for each published update.

MSIX provides a Start entry and Windows-managed uninstall. NSIS remains the standard installer, including its desktop and startup shortcut options.
These options are not included in the optional MSIX package. Quit and uninstall an old NSIS install
before switching; MSIX does not upgrade that independent installation. Back up
preferences before migration: package file-system virtualization can change the
settings location, and uninstall can remove package-managed data. Install the
standalone browser-helper ZIP in a permanent user-owned directory rather than
loading it from WindowsApps. Test install, upgrade, saved settings, native capture,
loopback connectivity, tray behavior, and uninstall on a Windows test device
before publishing the first signed package.

NSIS builds and releases remain enabled and do not require MSIX signing credentials.
The separate MSIX workflow adds a package without replacing or removing the NSIS EXE.
