# Update channel manifests

The app fetches a signed manifest from:

- `https://raw.githubusercontent.com/caigg188/batteryharbor/main/updates/preview.json`
- `https://raw.githubusercontent.com/caigg188/batteryharbor/main/updates/stable.json`

The `.sig` beside each JSON is a detached Ed25519 signature over the exact JSON bytes.
The public key is embedded in `Sources/BatteryHarbor/UpdateStore.swift`; the private key
lives outside the repository (see `docs/analysis/auto-update-design.md`).

Sign a manifest after editing it:

```sh
swift scripts/sign_update_manifest.swift updates/preview.json /secure/path/preview.ed25519
```

For a release, `scripts/update_update_manifest.py` updates the size/hash/URL fields and signs in one step; see `docs/RELEASE.md`.

The release pipeline must publish a ZIP whose size and SHA-256 match the `download`
object in the manifest, then replace the channel JSON and signature. A placeholder
manifest for the current build is committed so a fresh build can verify the feed
without reporting a false update.

Example for a release:

```sh
BATTERYHARBOR_VERSION=0.9.2 BATTERYHARBOR_BUILD=30 ./build.sh
scripts/make_update_zip.sh build.noindex/BatteryHarbor.app /tmp/BatteryHarbor-0.9.2.zip
# Fill /tmp/BatteryHarbor-0.9.2.zip's size and SHA-256 into updates/preview.json,
# then sign it with scripts/sign_update_manifest.swift.
```
