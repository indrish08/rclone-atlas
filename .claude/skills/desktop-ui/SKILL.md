---
name: desktop-ui
description: Frontend conventions for the Rclone Atlas React UI (IPC, state, virtualisation, accessibility, safe rendering). Use when editing src/.
---

# Desktop UI conventions

* Stack: React 19, TypeScript strict, Vite, Tailwind v4, shadcn-style components on `radix-ui`, TanStack
  Query + Virtual, Zustand, Zod, Vitest + Testing Library.
* Backend access only through `src/lib/ipc.ts` (`api.*`, `onEvent`). Types come from `src/types/ipc.ts`;
  byte counts are `ByteCount` (number or string): use `@/lib/bytes`. Remote paths via `@/lib/paths`.
* In tests use `src/test/mockIpc.ts`; never call Tauri directly.
* Rendering: remote-provided strings (names, errors, paths) are text only. No `dangerouslySetInnerHTML`,
  no turning them into links/URLs.
* Cache state must be visible: `notIndexed` != empty, `offlineCached`/`refreshFailed` keep the old entries
  on screen with a status. Never flash an empty folder because a refresh failed.
* Lists over a few hundred rows are virtualised. Subscribe to events once (store/hook), not per row.
* Destructive actions: explicit confirmation dialog naming what will be deleted; never offered for a remote
  root; do not auto-retry. Show real progress only (no invented ETA/percent when `totalBytes` is null).
* Accessibility: keyboard-complete navigation, visible focus, ARIA roles for tree/list/tabs, respect
  reduced motion, contrast in light and dark.
* Respect file ownership; shared primitives live in `src/components/ui` (W6).
* Checks: `npm run lint`, `npm run typecheck`, `npm run test`, `npm run build`.
