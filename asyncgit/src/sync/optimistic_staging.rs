//! Optimistic staging infrastructure.
//!
//! Allows the UI to immediately reflect staging/unstaging operations
//! without waiting for blocking git2 index writes. The actual git2
//! operation runs in a background thread via [`rayon_core::spawn`].

#![allow(clippy::result_unit_err)]

use std::sync::{Arc, Mutex};

use crate::sync::diff::DiffLinePosition;

/// A pending hunk-level staging change.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PendingHunk {
	/// The file path this hunk belongs to.
	pub path: String,
	/// The hash of the hunk being staged.
	pub hunk_hash: u64,
}

/// A pending line-level staging change.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PendingLines {
	/// The file path these lines belong to.
	pub path: String,
	/// The positions of lines being staged/unstaged.
	pub positions: Vec<DiffLinePosition>,
	/// True if these lines are being staged, false if unstaged.
	pub is_stage: bool,
}

/// Event types that can be sent when a background verification completes.
#[derive(Clone, Debug)]
pub enum VerifyResult {
	/// The background verification succeeded.
	Success,
	/// The background verification failed with an error.
	Error(String),
}

/// Tracks pending (optimistic) staging changes before git2 confirms them.
///
/// The UI reads from this store to paint hunks as staged/unstaged
/// immediately. Background verifiers call [`OptimisticStaging::remove`]
/// once they succeed, after which normal rendering takes over.
#[derive(Clone)]
pub struct OptimisticStaging {
	pending_hunks: Arc<Mutex<Vec<PendingHunk>>>,
	pending_lines: Arc<Mutex<Vec<PendingLines>>>,
}

impl Default for OptimisticStaging {
	fn default() -> Self {
		Self::new()
	}
}

impl OptimisticStaging {
	/// Create a new [`OptimisticStaging`] store.
	pub fn new() -> Self {
		Self {
			pending_hunks: Arc::new(Mutex::new(Vec::new())),
			pending_lines: Arc::new(Mutex::new(Vec::new())),
		}
	}

	/// Mark that hunks from *file* are optimistically being staged.
	/// Returns the list of added hunk hashes so callers can track them.
	pub fn add_pending_hunk(
		&self,
		path: String,
		hunk_hash: u64,
	) -> Result<u64, ()> {
		let mut lock = self.pending_hunks.lock().map_err(|_| ())?;
		lock.push(PendingHunk { path, hunk_hash });
		Ok(hunk_hash)
	}

	/// Remove a hunk from the pending set (background verifier confirmed).
	pub fn remove_pending_hunk(
		&self,
		path: &str,
		hunk_hash: u64,
	) -> Result<(), ()> {
		let mut lock = self.pending_hunks.lock().map_err(|_| ())?;
		lock.retain(|p| p.path != path || p.hunk_hash != hunk_hash);
		Ok(())
	}

	/// Check if a hunk hash is currently pending for a given file.
	pub fn is_hunk_pending(
		&self,
		path: &str,
		hunk_hash: Option<u64>,
	) -> Result<bool, ()> {
		let lock = self.pending_hunks.lock().map_err(|_| ())?;
		hunk_hash.map_or_else(
			|| {
				Ok(!lock.is_empty()
					&& lock.iter().any(|p| p.path == path))
			},
			|target| {
				Ok(lock
					.iter()
					.any(|p| p.path == path && p.hunk_hash == target))
			},
		)
	}

	/// Mark that lines from *file* are optimistically being staged/unstaged.
	pub fn add_pending_lines(
		&self,
		path: String,
		positions: Vec<DiffLinePosition>,
		is_stage: bool,
	) -> Result<(), ()> {
		let mut lock = self.pending_lines.lock().map_err(|_| ())?;
		lock.push(PendingLines {
			path,
			positions,
			is_stage,
		});
		Ok(())
	}

	/// Remove line-level pending changes for a file (confirmed by bg verifier).
	pub fn remove_pending_lines(&self, path: &str) -> Result<(), ()> {
		let mut lock = self.pending_lines.lock().map_err(|_| ())?;
		lock.retain(|p| p.path != path);
		Ok(())
	}

	/// Check if any line-level pending changes exist for a given file.
	pub fn has_pending_lines(&self, path: &str) -> Result<bool, ()> {
		let lock = self.pending_lines.lock().map_err(|_| ())?;
		Ok(lock.iter().any(|p| p.path == path))
	}

	/// Get all pending line changes for a file (for computing affected ranges).
	pub fn get_pending_lines_for_file(
		&self,
		path: &str,
	) -> Result<Option<Vec<PendingLines>>, ()> {
		let lock = self.pending_lines.lock().map_err(|_| ())?;
		Ok(lock
			.iter()
			.filter(|p| p.path == path)
			.cloned()
			.collect::<Vec<_>>()
			.into_iter()
			.next()
			.map(|lines| vec![lines]))
	}

	/// Clear all pending changes (rollback on error or explicit reset).
	pub fn rollback_all(&self) -> Result<(), ()> {
		let mut hunks = self.pending_hunks.lock().map_err(|_| ())?;
		hunks.clear();
		let mut lines = self.pending_lines.lock().map_err(|_| ())?;
		lines.clear();
		Ok(())
	}

	/// Mark that a specific hunk was rolled back (bg verify failed).
	pub fn rollback_hunk(
		&self,
		path: &str,
		hunk_hash: u64,
	) -> Result<(), ()> {
		let mut lock = self.pending_hunks.lock().map_err(|_| ())?;
		lock.retain(|p| p.path != path || p.hunk_hash != hunk_hash);
		Ok(())
	}

	/// Mark that a specific set of lines was rolled back.
	pub fn rollback_lines(&self, path: &str) -> Result<(), ()> {
		let mut lock = self.pending_lines.lock().map_err(|_| ())?;
		lock.retain(|p| p.path != path);
		Ok(())
	}

	/// Check if there are any pending hunks at all.
	pub fn has_any_pending_hunks(&self) -> Result<bool, ()> {
		Ok(!self.pending_hunks.lock().map_err(|_| ())?.is_empty())
	}

	/// Check if there are any pending line changes at all.
	pub fn has_any_pending_lines(&self) -> Result<bool, ()> {
		Ok(!self.pending_lines.lock().map_err(|_| ())?.is_empty())
	}
}
