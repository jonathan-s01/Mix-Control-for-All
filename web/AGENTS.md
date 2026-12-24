# Web client rules

Plain HTML and JavaScript thin client in web/, served by sb-server. Screen reader first; see web/README.md for the review checklist.

## Test

- Unit tests: cd web && npm test
- Browser and accessibility tests (Playwright and axe): cd web && npm ci && npx playwright install --with-deps chromium-headless-shell, then cargo build -p sb-server (from the root), then npm run test:browser
- Announcements use aria-live regions. Dependencies in package.json are pinned.
