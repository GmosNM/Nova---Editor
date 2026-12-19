use std::{
    collections::HashSet,
    env, fs,
    io::Write as _,
    os::windows::process::CommandExt,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::platform::fs::atomic_replace_file;

mod repo;
mod remote;
mod diff;
mod commit;
mod branches;
mod tags;
mod stash;
mod history;
mod operations;
mod conflicts;
mod worktrees;
mod submodules;
mod lfs;
mod auth;
mod oplog;

pub(crate) use repo::*;
pub(crate) use remote::*;
pub(crate) use diff::*;
pub(crate) use commit::*;
pub(crate) use branches::*;
pub(crate) use tags::*;
pub(crate) use stash::*;
pub(crate) use history::*;
pub(crate) use operations::*;
pub(crate) use conflicts::*;
pub(crate) use worktrees::*;
pub(crate) use submodules::*;
pub(crate) use lfs::*;
pub(crate) use auth::*;
pub(crate) use oplog::*;
