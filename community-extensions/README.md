# Publish a community extension

Nova's catalog is hosted on GitHub Pages and GitHub Releases, so developers publish extensions by opening a pull request that adds a signed package folder here. No Nova account or upload server is required.

## What CI publishes

After a submission is merged, `.github/workflows/extensions.yml` scans `community-extensions/*/extension.json` and builds each package into a `.novaext` release asset, updates the catalog at `https://gmosnm.github.io/Nova---Editor/extensions/index.json`, and deploys the catalog site.

- Community packages keep the developer's `extension.sig`; CI never signs them with the official Nova key.
- Published packages must have a valid `extension.sig`. Pull-request validation may build unsigned packages when the signing secret is unavailable, but merged packages without a valid signature fail the publish build.
- Community extensions cannot use the reserved `nova` publisher, duplicate an existing extension id, contain a private signing key, or be marked verified/featured.
- The catalog site marks them **Community**. In Nova, users see **Signed by untrusted key `<key_id>`** and must explicitly check **Trust this signer key before installing** (or add the key to `trusted_keys.json`). The signature proves the package came from the holder of your key and was not modified afterward.

## 1. Create and test your package

A package is a folder with `extension.json` at its root plus your extension files. Keep your working package outside this repository while developing:

```powershell
Nova.exe extension scaffold my-extension --dir .\work
Nova.exe extension validate .\work\my-extension
Nova.exe extension test .\work\my-extension
```

Edit `extension.json` so `publisher` is your name/org (not `nova`) and `name` is your extension name. The extension id is `<publisher>.<name>` in lowercase. Include `categories`, a clear `description`, and optional `icon`/`screenshots` files referenced from the manifest.

## 2. Generate a signing key and sign the package

```powershell
Nova.exe extension keygen --out .\nova-key.txt
Nova.exe extension sign .\work\my-extension --key .\nova-key.txt
Nova.exe extension validate .\work\my-extension
```

`keygen` prints the public key and key id. Keep `nova-key.txt` private and outside the package folder: never commit, upload, email, or paste it anywhere. The generator rejects packages containing a private key string, but do not rely on that check.

`sign` writes `extension.sig` into the package folder. The signature covers every package file except `extension.sig`, `.git`, and `target`, so run `sign` again after changing any file in the package.

## 3. Upload the package

### Option A: GitHub website upload

1. Fork `GmosNM/Nova---Editor`.
2. In your fork, create the folder `community-extensions/<your-folder>` if needed.
3. Open **Add file -> Upload files**, upload the **contents** of your package folder (including `extension.json` and `extension.sig`, but not `nova-key.txt`), and commit the changes to a new branch.
4. Open a pull request against `main`.

### Option B: Git

```powershell
git checkout -b add-my-extension
# Copy your package (with extension.sig) into community-extensions/my-extension/
git add community-extensions/my-extension
git commit -m "Add my-extension community extension"
git push origin add-my-extension
```

Then open a pull request against `main`. Include a short description of what the extension does and how you tested it.

## 4. Review and publication

Pull-request CI validates the manifest, builds the package, verifies any supplied signature, and fails if two packages share an extension id. Maintainers review submissions before merging. If you change files after review, re-sign and push the update so `extension.sig` matches the new contents.

After merge, the catalog workflow publishes the release asset and Pages catalog automatically. The extension appears in Nova's Marketplace and can be suggested by language auto-detection when its manifest contributes matching `languages` metadata.

## 5. Publish updates

1. Bump `version` in `extension.json`.
2. Re-sign the package with your key: `Nova.exe extension sign .\work\my-extension --key .\nova-key.txt`.
3. Replace the files in `community-extensions/<your-folder>/` in a pull request.

Users who trusted your key id can install updates with the normal review flow. If you lose your private key, generate a new one; the new `extension.sig` will carry a new key id that users must trust explicitly.
