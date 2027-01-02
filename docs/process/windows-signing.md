# Windows code signing (SignPath Foundation)

The Release workflow signs the Windows installers (setup `.exe` and `.msi`)
with a free certificate from the [SignPath Foundation](https://signpath.org),
which sponsors open-source projects. Signed files show **SignPath Foundation**
as the publisher. macOS signing is not done (the Apple Developer Program is
paid).

The workflow is already in place ([release.yml](../../.github/workflows/release.yml),
steps "Upload unsigned Windows installers", "Sign with SignPath", "Use the
signed installers and verify the signatures"). It stays **off** — releases are
simply unsigned — until the `SIGNPATH_API_TOKEN` secret exists.

## What triggers signing

All of: runner is Windows · secret `SIGNPATH_API_TOKEN` exists · the run is on
`main` or a `v*` tag. Branch test builds are never signed. Once on, a signed
build whose installer has no *Valid* Authenticode signature **fails** the job
(nothing unsigned is published by mistake).

## One-time setup (needs you — accounts and approval)

1. **Apply** for the free OSS certificate at <https://signpath.org> (the
   "apply" page). They check that the project is open source (GPL-3.0-or-later
   ✔), public (✔), has an automated build (✔ `release.yml`), and that maintainers
   use two-factor authentication on GitHub and SignPath. Link
   [CODE_SIGNING_POLICY.md](../../CODE_SIGNING_POLICY.md) as the policy page.
   Approval is by hand and can take a while.
2. **In SignPath** (after approval): create the project (slug `halo`), add the
   GitHub trusted build system as SignPath's setup wizard describes, and create
   a signing policy (slug `release-signing`) restricted to the `main` branch
   and `v*` tags. Use this artifact configuration:

   ```xml
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="*.exe">
         <authenticode-sign/>
       </pe-file>
       <msi-file path="*.msi">
         <authenticode-sign/>
       </msi-file>
     </zip-file>
   </artifact-configuration>
   ```

   (If SignPath's editor shows a different schema, follow it: the artifact is a
   zip with the installers at its top level.)
3. **In GitHub** (repo → Settings → Secrets and variables → Actions):
   - secret `SIGNPATH_API_TOKEN` — a SignPath API token for a CI user;
   - variable `SIGNPATH_ORGANIZATION_ID` — your SignPath organization id;
   - optional variables `SIGNPATH_PROJECT_SLUG` (default `halo`) and
     `SIGNPATH_POLICY_SLUG` (default `release-signing`).
4. **Try it:** Actions → Release → Run workflow on `main`, tick the Windows
   packages. In the job log, "Use the signed installers…" prints each file's
   status and signer. On a Windows PC: right-click the installer → Properties →
   *Digital Signatures*, or `Get-AuthenticodeSignature .\halo-…-setup.exe`.
5. **Update the status line** in [CODE_SIGNING_POLICY.md](../../CODE_SIGNING_POLICY.md)
   (it says Windows installers are unsigned until approval) the README's last
   lines, and "Installing" in [GUIDE.md](../GUIDE.md).

## Notes

- Only the installers are signed, not the `halo.exe` inside them. Signing that
  too means signing before packaging (cargo-packager `sign_command`): a later
  improvement.
- Windows SmartScreen may still warn briefly for new releases; the reputation
  of the shared SignPath Foundation certificate builds over time.
- The signed artifact keeps the original file names, so the rest of the
  workflow (Debian install test, publishing) is unchanged.
- This could not be tested end to end without an approved SignPath project:
  the first signed release is the real test. The no-secret path (unsigned
  releases) is unchanged.
