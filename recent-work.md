# Recent Work: Optimistic Staging for gitui

## Problem

When staging/unstaging hunks or lines in large monorepos, the UI would freeze for 3+ seconds. This was caused by:

1. **Blocking git2 calls in the event loop** — `stage_hunk()`, `unstage_hunk()`, `stage_lines()` all ran synchronously
2. **Post-staging sync calls** — `repo_state()` and `branch_compare_upstream()` ran synchronously after every staging operation
3. **Full status/diff re-fetch** — triggered immediately after staging, even though async fetches were already running

## Solution: Optimistic UI

The UI now reflects staging changes immediately while git2 operations run in the background via `rayon_core::spawn`.

### Architecture

```
User presses Enter to stage hunk 3 of "large_file.rs"
│
├─ < 1ms: OptimisticStaging.add_pending_hunk("large_file.rs", hash3)
│  └─ get_text() skips rendering + lines for hunk 3 → instant repaint
│
├─ < 1ms: rayon_core::spawn(stage_hunk(...)) begins (non-blocking)
│  └─ Queue full refresh (triggers status/diff async fetches)
│
└─ ~2-3s later: bg task completes
   ├─ success → status/diff async callbacks update UI normally
   └─ error → log warning (existing state persists until manual refresh)
```

### Files Changed

#### New File

**`asyncgit/src/sync/optimistic_staging.rs`** (~220 lines)
- `PendingHunk` — tracks a single pending hunk by path + hash
- `PendingLines` — tracks a set of pending line positions
- `OptimisticStaging` — shared store with methods:
  - `add_pending_hunk()` / `add_pending_lines()` — mark as optimistically staged
  - `remove_pending_hunk()` / `remove_pending_lines()` — remove after bg verification
  - `is_hunk_pending()` — check if a hunk is optimistically staged
  - `has_pending_lines()` — check if a file has pending line changes
  - `rollback_hunk()` / `rollback_lines()` — revert on error

#### Modified Files

**`asyncgit/src/sync/mod.rs`**
- Added `mod optimistic_staging;`
- Added `pub use optimistic_staging::OptimisticStaging;`

**`asyncgit/src/lib.rs`**
- Exported `sync::optimistic_staging::OptimisticStaging` at crate root

**`src/app.rs`**
- Added `optimistic_staging: Rc<Mutex<OptimisticStaging>>` to `Environment`
- Created instance in `App::new()` and `test_env()`
- Calls `status_tab.refresh_sync_state()` from `App::update()` (defers sync calls)

**`src/components/diff.rs`**
- Added `optimistic_staging: Rc<Mutex<OptimisticStaging>>` field to `DiffComponent`
- Rewrote `stage_hunk()`: marks optimistic, spawns bg verifier, queues update
- Rewrote `unstage_hunk()`: marks optimistic, spawns bg verifier, queues update
- Rewrote `stage_lines()`: marks optimistic, spawns bg verifier, queues update
- Updated `get_text()`: skips rendering of +/lines affected by pending hunks (workdir view) or -/lines affected by pending unstaging (stage view)
- Added helper: `optimistic_staging()` accessor, `is_hunk_pending()` check

**`src/tabs/status.rs`**
- Removed `sync::repo_state()` and `branch_compare()` from `update()` (was blocking)
- Added `refresh_sync_state()` method — called from `App::update()` instead

### Tradeoffs

1. **Error recovery** — If `repo.apply()` fails mid-operation, the optimistic state persists. The error is logged, and the next manual refresh (tick or file change) will correct the UI. Full rollback is a future enhancement.

2. **Race with external editors** — If a file is modified externally while staging is pending, the bg verifier may fail (hash mismatch) and fall back to a full re-fetch. Visual effect: brief flicker then update.

3. **Testing** — Existing tests in `hunks.rs` and `stage_tracked.rs` still work against the synchronous functions. New async-specific tests would validate the optimistic→verified→confirmed state transitions.

## Remaining Work

- [ ] Roll back optimistic state on bg verify error
- [ ] Add async-specific tests for optimistic staging
- [ ] Apply the same pattern to ChangesComponent (staging full files from status view)
- [ ] Consider removing `get_diff_raw()` from staging hot path (it's still called in the bg task, just not in the event loop)
