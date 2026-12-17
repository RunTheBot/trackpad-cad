# Releasing the Inventor add-in

The Inventor add-in (`native/inventor-dotnet`) references Autodesk's `Autodesk.Inventor.Interop.dll`. That file ships only with Inventor, so GitHub's CI runners cannot build the add-in. Instead the built add-in is committed, and the release workflow packages it as it is.

## What is committed

`native/inventor-dotnet/prebuilt/` holds two files built from our own code. They do not contain any Autodesk code:

- `TrackPadCad.Inventor.dll`
- `TrackPadCad.Inventor.deps.json`

`scripts/package-release.mjs` copies them into the Windows package as `inventor/`. The ZIP and the NSIS installer both include that folder, and the desktop app's **Install add-in** button installs from it. The packaging step fails if either file is missing, so a release can never ship without the add-in again. (v2.4.0 did, because the workflow only warned.)

## Rebuilding after changing the add-in

Do this on a Windows machine with Inventor installed, whenever anything in `native/inventor-dotnet/*.cs` or the `.csproj` changes, and before every release:

```powershell
cd native/inventor-dotnet
dotnet build -c Release
Copy-Item bin/Release/net10.0-windows/TrackPadCad.Inventor.dll, bin/Release/net10.0-windows/TrackPadCad.Inventor.deps.json prebuilt/ -Force
```

The project looks for Inventor 2027 at `C:\Program Files\Autodesk\Inventor 2027\Bin`. For another install, pass `-p:InventorBin="<path to Inventor Bin>"`.

Commit the two files with the source change.

## Release checklist

1. Bump the version in `Cargo.toml`, `Cargo.lock` and `native/inventor-dotnet/TrackPadCad.Inventor.csproj`.
2. Rebuild the add-in as above so the committed DLL carries the same version.
3. Add `.github/releases/vX.Y.Z.md`.
4. Commit, push `main`, then tag `vX.Y.Z` and push the tag. The release workflow does the rest.

## Alternatives considered

Committing the Autodesk interop DLL, an encrypted copy decrypted in CI, a self-hosted runner, and late-bound COM without the interop DLL were all weighed. Committing our own build was chosen because it needs no Autodesk files and no secrets.
