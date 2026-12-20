# Nova uninstall feedback service

The Nova uninstaller asks why the user is uninstalling and POSTs this JSON to
the endpoint compiled into the build:

```json
{
  "reason": "Missing a feature I need",
  "details": "Optional free-form details",
  "version": "1.0.0-rc.1",
  "installed_version": "1.0.0-rc.1",
  "platform": "Windows x64 (windows)",
  "submitted_at_unix": 1760000000
}
```

This Cloudflare Worker receives that request and opens a GitHub issue in
`GmosNM/Nova---Editor` with a server-held fine-grained token. The token is never
embedded in the Nova executable or setup program.

## Deploy

1. Create a fine-grained GitHub token scoped to `GmosNM/Nova---Editor` with
   **Issues: Read and write** and **Metadata: Read-only**. Do not use a token
   with broader repository access.
2. Install Wrangler (`npm install -g wrangler` or use `npx wrangler`) and log in:
   `wrangler login`.
3. From this directory, set the secret and deploy:

   ```powershell
   wrangler secret put GITHUB_TOKEN
   wrangler deploy
   ```

   Optionally create an `uninstall-feedback` label in the GitHub repository and
   set `ISSUE_LABELS = "uninstall-feedback"` in `wrangler.toml` before deploying.
4. Copy the deployed URL (for example
   `https://nova-uninstall-feedback.<account>.workers.dev`) into the GitHub
   repository variable `NOVA_UNINSTALL_FEEDBACK_URL`.
5. Rebuild Nova (or rerun the release workflow) so
   `option_env!("NOVA_UNINSTALL_FEEDBACK_URL")` is compiled in. For local tests,
   set the same name as a runtime environment variable instead.

## Response

Success (`200`):

```json
{ "issue_url": "https://github.com/GmosNM/Nova---Editor/issues/12", "issue_number": 12 }
```

Errors return JSON `{ "error": "..." }` with `400` (bad request), `405`, `413`,
`415`, or `502` (GitHub failure). The client shows the error on the uninstall
summary screen and does not retry automatically.

## Test locally

```powershell
wrangler dev
curl.exe -X POST http://127.0.0.1:8787 `
  -H "Content-Type: application/json" `
  -d '{"reason":"Just testing / no longer needed","details":"local test","version":"1.0.0-rc.1","installed_version":"1.0.0-rc.1","platform":"Windows x64 (windows)","submitted_at_unix":1760000000}'
```

For `wrangler dev`, put `GITHUB_TOKEN=...` in a local `.dev.vars` file (never
commit it) or pass it through your shell environment.

## Abuse and privacy notes

- The endpoint is necessarily reachable by the desktop client. GitHub issues
  can be spammed if the URL is discovered; enable Cloudflare rate limiting/WAF
  rules or a Turnstile/proxy in front of the Worker for a public deployment.
- Users may type personal information into the optional details field and are
  told it is submitted to the public GitHub issue tracker. Keep that warning in
  the uninstaller UI if you customize it.
- Feedback submission is best-effort: uninstall cleanup proceeds even when the
  relay is unreachable or returns an error.
