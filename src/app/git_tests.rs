use crate::git::*;
use super::*;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> PathBuf {
    let directory = env::temp_dir().join(format!(
        "nova-git-{tag}-{}-{}",
        std::process::id(),
        NEXT_ATOMIC_SAVE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn cleanup(path: &Path) {
    for _ in 0..100 {
        if fs::remove_dir_all(path).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !path.exists(),
        "temporary directory still locked: {}",
        path.display()
    );
}

fn git(repo: &Path, args: &[&str]) -> Vec<u8> {
    run_git(repo, args).unwrap()
}

fn init_repo(root: &Path) -> PathBuf {
    let repo = root.join("repo");
    let template = root.join("template");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&template).unwrap();
    let template_arg = format!("--template={}", template.display());
    git(&repo, &["init", "-q", "-b", "main", &template_arg]);
    git(&repo, &["config", "user.name", "Nova test"]);
    git(&repo, &["config", "user.email", "nova@example.invalid"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    repo
}

fn write(repo: &Path, path: &str, content: &str) {
    fs::write(repo.join(path), content).unwrap();
}

fn commit_all(repo: &Path, message: &str) -> String {
    git(repo, &["add", "-A"]);
    let output = run_git_raw(
        repo,
        &[
            "-c",
            "user.name=Nova test",
            "-c",
            "user.email=nova@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            message,
        ],
    )
    .unwrap();
    assert!(
        output.status.success(),
        "commit failed: {}",
        failure_detail(&output)
    );
    resolve_commit(repo, "HEAD").unwrap()
}

#[test]
fn diff_parser_and_partial_line_staging_round_trip() {
    let root = temp_dir("partial");
    let repo = init_repo(&root);
    write(&repo, "file.txt", "one\ntwo\nthree\nfour\nfive\nsix\n");
    commit_all(&repo, "initial");
    write(&repo, "file.txt", "one\nTWO\nthree\nFOUR\nfive\nSIX\n");
    let diff = file_diff(&repo, "file.txt", false).unwrap();
    assert!(!diff.hunks.is_empty());
    let changed = diff.changed_line_count();
    assert_eq!(changed, 6, "3 removals + 3 additions: {}", diff.raw);
    let hunk_index = 0;
    let additions: Vec<usize> = diff.hunks[hunk_index]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.kind == DiffLineKind::Addition && line.text == "FOUR")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(additions.len(), 1);
    stage_lines(&repo, "file.txt", &[(hunk_index, additions.clone())]).unwrap();
    let staged = String::from_utf8_lossy(&git(&repo, &["diff", "--cached", "--no-color"])).into_owned();
    assert!(staged.contains("+FOUR"), "{staged}");
    assert!(!staged.contains("+TWO"), "{staged}");
    let unstaged = String::from_utf8_lossy(&git(&repo, &["diff", "--no-color"])).into_owned();
    assert!(unstaged.contains("+TWO"), "{unstaged}");
    assert!(!unstaged.contains("+FOUR"), "{unstaged}");
    let staged_diff = file_diff(&repo, "file.txt", true).unwrap();
    let staged_additions: Vec<usize> = staged_diff.hunks[0]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.kind == DiffLineKind::Addition && line.text == "FOUR")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(staged_additions.len(), 1);
    unstage_lines(&repo, "file.txt", &[(0, staged_additions)]).unwrap();
    let staged = String::from_utf8_lossy(&git(&repo, &["diff", "--cached", "--no-color"])).into_owned();
    assert!(staged.trim().is_empty(), "{staged}");

    let discard_change: Vec<usize> = diff.hunks[0]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            line.kind != DiffLineKind::Context
                && (line.text == "six" || line.text == "SIX")
        })
        .map(|(index, _)| index)
        .collect();
    discard_lines(&repo, "file.txt", &[(hunk_index, discard_change)]).unwrap();
    let content = fs::read_to_string(repo.join("file.txt")).unwrap();
    assert!(content.contains("\nsix\n"), "{content:?}");
    assert!(!content.contains("\nSIX\n"), "{content:?}");

    let diff = file_diff(&repo, "file.txt", false).unwrap();
    stage_hunk(&repo, "file.txt", 0).unwrap();
    let staged = String::from_utf8_lossy(&git(&repo, &["diff", "--cached", "--no-color"])).into_owned();
    assert!(staged.contains("+FOUR"), "{staged}");
    unstage_hunk(&repo, "file.txt", 0).unwrap();
    let staged = String::from_utf8_lossy(&git(&repo, &["diff", "--cached", "--no-color"])).into_owned();
    assert!(staged.trim().is_empty(), "{staged}");

    let all: Vec<(usize, Vec<usize>)> = diff
        .hunks
        .iter()
        .enumerate()
        .map(|(i, hunk)| (i, hunk.selectable_lines()))
        .collect();
    discard_lines(&repo, "file.txt", &all).unwrap();
    assert_eq!(
        fs::read_to_string(repo.join("file.txt")).unwrap(),
        "one\ntwo\nthree\nfour\nfive\nsix\n"
    );

    write(&repo, "new.txt", "alpha\nbeta\ngamma\n");
    let diff = file_diff(&repo, "new.txt", false).unwrap();
    assert!(diff.untracked);
    assert_eq!(diff.changed_line_count(), 3);
    let additions: Vec<usize> = diff.hunks[0]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.kind == DiffLineKind::Addition && line.text == "beta")
        .map(|(index, _)| index)
        .collect();
    stage_lines(&repo, "new.txt", &[(0, additions)]).unwrap();
    let staged = String::from_utf8_lossy(&git(&repo, &["diff", "--cached", "--no-color"])).into_owned();
    assert!(staged.contains("+beta"), "{staged}");
    assert!(!staged.contains("+alpha"), "{staged}");
    unstage_path(&repo, "new.txt").unwrap();
    let staged = String::from_utf8_lossy(&git(&repo, &["diff", "--cached", "--no-color"])).into_owned();
    assert!(staged.trim().is_empty(), "{staged}");
    discard_path(&repo, "new.txt").unwrap();
    assert!(!repo.join("new.txt").exists());
    cleanup(&root);
}

#[test]
fn status_and_commit_log_handle_non_utf8_messages_and_unsafe_paths() {
    let bytes = b"# branch.oid 1234567890123456789012345678901234567890\0# branch.head main\0# branch.ab +1 -2\0\
1 M. N... 100644 100644 100644 a b caf\xe9.txt\0";
    let status = parse_status_output(Path::new("C:\\repo"), bytes).unwrap();
    assert_eq!(status.ahead, Some(1));
    assert_eq!(status.behind, Some(2));
    assert_eq!(status.entries.len(), 1);
    assert!(status.entries[0].path.contains("caf"));
    assert!(parse_status_output(Path::new("C:\\repo"), b"? ..\\outside.txt\0").is_err());

    let log = b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\x1f\x1fNova\x1fnova@example.invalid\x1f2026-01-01T00:00:00Z\x1fHEAD -> main, tag: v1\x1fbroken \xff message\x1e";
    let nodes = parse_commit_log(log);
    assert_eq!(nodes.len(), 1);
    assert!(nodes[0].subject.contains("broken"));
    assert!(nodes[0].refs.iter().any(|r| r.kind == RefKind::Head));
    assert!(nodes[0].refs.iter().any(|r| r.kind == RefKind::Tag && r.name == "v1"));

    let root = temp_dir("encoding");
    let repo = init_repo(&root);
    write(&repo, "message.txt", "hello\n");
    git(&repo, &["add", "message.txt"]);
    let latin1 = root.join("latin1.txt");
    fs::write(&latin1, b"Committed caf\xe9\n").unwrap();
    git(
        &repo,
        &[
            "-c",
            "user.name=Nova test",
            "-c",
            "user.email=nova@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "i18n.commitEncoding=ISO-8859-1",
            "commit",
            "-q",
            "-F",
            latin1.to_str().unwrap(),
        ],
    );
    let graph = commit_graph(&repo, 10).unwrap();
    assert_eq!(graph.len(), 1);
    assert!(!graph[0].subject.is_empty());
    let recent = recent_commit_messages(&repo, 5).unwrap();
    assert!(!recent.is_empty());
    cleanup(&root);
}

#[test]
fn commit_options_templates_branches_tags_and_stash_work() {
    let root = temp_dir("ops");
    let repo = init_repo(&root);
    write(&repo, "a.txt", "base\n");
    let initial = commit_all(&repo, "initial");
    let template = root.join("commit-template.txt");
    fs::write(&template, "Template subject\n\nBody\n").unwrap();
    git(
        &repo,
        &["config", "commit.template", template.to_str().unwrap()],
    );
    assert!(commit_template(&repo).unwrap().contains("Template subject"));

    write(&repo, "a.txt", "base\nchange\n");
    stage_path(&repo, "a.txt").unwrap();
    let committed = commit(
        &repo,
        &CommitRequest {
            message: "Add change".into(),
            amend: false,
            signoff: true,
            coauthor_name: "Pair Dev".into(),
            coauthor_email: "pair@example.invalid".into(),
        },
    )
    .unwrap();
    assert!(committed.message.contains("Committed"));
    let body = String::from_utf8_lossy(&git(&repo, &["log", "-1", "--format=%B"])).into_owned();
    assert!(body.contains("Add change"));
    assert!(body.contains("Signed-off-by:"));
    assert!(body.contains("Co-authored-by: Pair Dev <pair@example.invalid>"));
    let before_amend = resolve_commit(&repo, "HEAD").unwrap();
    commit(
        &repo,
        &CommitRequest {
            message: "Add improved change".into(),
            amend: true,
            signoff: false,
            coauthor_name: String::new(),
            coauthor_email: String::new(),
        },
    )
    .unwrap();
    let amended = resolve_commit(&repo, "HEAD").unwrap();
    assert_ne!(before_amend, amended);
    let no_edit_amend = commit(
        &repo,
        &CommitRequest {
            amend: true,
            ..CommitRequest::default()
        },
    )
    .unwrap();
    assert!(no_edit_amend.message.contains("Amended"));
    assert!(resolve_commit(&repo, "HEAD").is_ok());
    let recent = recent_commit_messages(&repo, 5).unwrap();
    assert!(recent[0].contains("Add improved change"));
    assert!(!commit(&repo, &CommitRequest::default()).is_ok());

    let created = create_branch(&repo, "feature/work", Some(&initial), false).unwrap();
    assert!(created.message.contains("feature/work"));
    assert!(existing_branches(&repo).unwrap().contains(&"feature/work".into()));
    rename_branch(&repo, "feature/work", "feature/renamed").unwrap();
    checkout_branch(&repo, "feature/renamed").unwrap();
    assert_eq!(repo_status(&repo).unwrap().branch, "feature/renamed");
    assert!(delete_branch(&repo, "feature/renamed", false).is_err());
    checkout_branch(&repo, "main").unwrap();
    let comparison = compare_branch(&repo, "feature/renamed").unwrap();
    assert_eq!(comparison.merge_base, initial);
    assert_eq!(comparison.ahead, 1);
    let deleted = delete_branch(&repo, "feature/renamed", true).unwrap();
    assert!(deleted.undo_hint.unwrap().contains("git branch"));

    let tag = create_tag(&repo, "v1.0", None, Some("Release one")).unwrap();
    assert!(tag.message.contains("annotated"));
    create_tag(&repo, "light", Some(&initial), None).unwrap();
    let tags = list_tags(&repo).unwrap();
    assert_eq!(tags.len(), 2);
    let annotated = tags.iter().find(|tag| tag.name == "v1.0").unwrap();
    assert!(annotated.annotated);
    assert_eq!(annotated.message, "Release one");
    assert!(delete_tag(&repo, "light").unwrap().undo_hint.is_some());

    write(&repo, "a.txt", "base\nchange\nstash me\n");
    write(&repo, "untracked.txt", "extra\n");
    let saved = stash_save(&repo, "work in progress", true).unwrap();
    assert!(saved.message.contains("stash"));
    let after_stash = repo_status(&repo).unwrap();
    assert!(
        after_stash.entries.is_empty(),
        "{:?}",
        after_stash.entries
    );
    let stashes = list_stashes(&repo).unwrap();
    assert_eq!(stashes.len(), 1);
    assert!(stashes[0].message.contains("work in progress"));
    stash_apply(&repo, &stashes[0].selector).unwrap();
    assert!(repo.join("untracked.txt").exists());
    assert_eq!(list_stashes(&repo).unwrap().len(), 1);
    discard_path(&repo, "a.txt").unwrap();
    fs::remove_file(repo.join("untracked.txt")).unwrap();
    stash_pop(&repo, &stashes[0].selector).unwrap();
    assert!(list_stashes(&repo).unwrap().is_empty());
    let saved = stash_save(&repo, "second", false).unwrap();
    assert!(saved.message.contains("stash"));
    let stashes = list_stashes(&repo).unwrap();
    assert_eq!(stashes.len(), 1);
    assert!(stash_drop(&repo, &stashes[0].selector).unwrap().undo_hint.unwrap().contains("stash apply"));
    assert!(stash_apply(&repo, "stash@{x}").is_err());
    cleanup(&root);
}

#[test]
fn reset_revert_cherry_pick_and_history_cleanup_are_recoverable() {
    let root = temp_dir("history");
    let repo = init_repo(&root);
    write(&repo, "file.txt", "one\ntwo\n");
    commit_all(&repo, "initial");
    write(&repo, "file.txt", "one\ntwo\nthree\n");
    commit_all(&repo, "add three");
    let second = resolve_commit(&repo, "HEAD").unwrap();
    write(&repo, "file.txt", "one\ntwo\nthree\nfour\n");
    commit_all(&repo, "add four");

    let details = commit_details(&repo, &second).unwrap();
    assert!(details.node.as_ref().unwrap().subject.contains("add three"));
    assert!(details.files.iter().any(|file| file.path == "file.txt"));
    assert!(details.diff.contains("+three"));

    create_branch(&repo, "side", Some("HEAD"), false).unwrap();
    checkout_branch(&repo, "side").unwrap();
    write(&repo, "side.txt", "side change\n");
    let side = commit_all(&repo, "side work");
    checkout_branch(&repo, "main").unwrap();
    let cherry = cherry_pick(&repo, &side).unwrap();
    assert!(cherry.message.contains("Cherry-picked"));
    assert!(repo.join("side.txt").exists());
    let reverted = revert_commit(&repo, &side).unwrap();
    assert!(reverted.message.contains("Reverted"));
    assert!(!repo.join("side.txt").exists());

    let squash_base = resolve_commit(&repo, "HEAD").unwrap();
    write(&repo, "file.txt", "one\ntwo\nthree\n");
    commit_all(&repo, "restore");
    let old_head = resolve_commit(&repo, "HEAD").unwrap();
    let squash = squash_last(&repo, 2, "squashed work").unwrap();
    assert!(squash.undo_hint.unwrap().contains(&old_head));
    assert_eq!(
        String::from_utf8_lossy(&git(&repo, &["log", "-1", "--format=%s"])).trim(),
        "squashed work"
    );
    let reworded = reword_last(&repo, "reworded work").unwrap();
    assert!(reworded.undo_hint.is_some());
    let before_undo = resolve_commit(&repo, "HEAD").unwrap();
    let parent = resolve_commit(&repo, "HEAD~1").unwrap();
    undo_last_commit_keep_changes(&repo).unwrap();
    assert_eq!(resolve_commit(&repo, "HEAD").unwrap(), parent);
    assert_eq!(resolve_commit(&repo, "ORIG_HEAD").unwrap(), before_undo);
    let reset = reset_to(&repo, &before_undo, ResetMode::Hard).unwrap();
    assert!(reset.undo_hint.unwrap().contains("--hard"));
    assert_eq!(resolve_commit(&repo, "HEAD").unwrap(), before_undo);
    let status = repo_status(&repo);
    assert!(status.is_ok());
    let _ = squash_base;

    let graph = commit_graph(&repo, 20).unwrap();
    assert!(!graph.is_empty());
    let blame = blame_file(&repo, "file.txt", Some(1), Some(2)).unwrap();
    assert_eq!(blame.len(), 2);
    assert_eq!(blame[0].content, "one");
    assert_eq!(blame[0].author, "Nova test");
    assert!(blame[0].date.contains("UTC"));
    let file_history = file_history(&repo, "file.txt").unwrap();
    assert!(!file_history.is_empty());
    let lines = line_history(&repo, "file.txt", 1).unwrap();
    assert!(!lines.is_empty());
    cleanup(&root);
}

#[test]
fn remote_publish_fetch_pull_conflicts_rebase_and_safe_rejection() {
    let root = temp_dir("remote-sync");
    let seed = init_repo(&root);
    write(&seed, "file.txt", "line\nother\n");
    commit_all(&seed, "initial seed");

    let origin = root.join("origin.git");
    let origin_arg = origin.to_str().unwrap().to_owned();
    run_git(&seed, &["init", "--bare", "-q", "-b", "main", &origin_arg]).unwrap();
    git(&seed, &["remote", "add", "origin", &origin_arg]);

    let published = push_current(&seed, Some("origin"), true).unwrap();
    assert!(published.message.contains("Published"), "{}", published.message);
    let status = repo_status(&seed).unwrap();
    assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    assert!(push_current(&seed, Some("missing-remote"), true).is_err());
    assert!(fetch(&seed, Some("missing-remote")).is_err());

    let clone = root.join("clone");
    let clone_arg = clone.to_str().unwrap().to_owned();
    run_git(
        &root,
        &[
            "clone",
            "-q",
            "--config",
            "core.autocrlf=false",
            &origin_arg,
            &clone_arg,
        ],
    )
    .unwrap();
    git(&clone, &["config", "user.name", "Nova test"]);
    git(&clone, &["config", "user.email", "nova@example.invalid"]);
    git(&clone, &["config", "commit.gpgsign", "false"]);
    git(&clone, &["config", "core.autocrlf", "false"]);
    assert!(!repo_status(&clone).unwrap().dirty());

    write(&seed, "file.txt", "seed1\nother\n");
    commit_all(&seed, "seed one");
    assert!(push_current(&seed, None, false).unwrap().message.contains("Pushed"));
    assert!(fetch(&clone, None).unwrap().message.contains("Fetched"));
    let status = repo_status(&clone).unwrap();
    assert_eq!(status.behind, Some(1));
    assert_eq!(status.ahead, Some(0));
    let pulled = pull(&clone, PullMode::FastForwardOnly).unwrap();
    assert!(pulled.message.contains("Fast-forward only"), "{}", pulled.message);
    assert_eq!(fs::read_to_string(clone.join("file.txt")).unwrap(), "seed1\nother\n");

    write(&seed, "file.txt", "seed2\nother\n");
    commit_all(&seed, "seed two");
    push_current(&seed, None, false).unwrap();
    write(&clone, "file.txt", "clone2\nother\n");
    commit_all(&clone, "clone two");
    fetch(&clone, Some("origin")).unwrap();
    let merged = pull(&clone, PullMode::Merge).unwrap();
    assert!(merged.warning, "{}", merged.message);
    assert!(merged.message.contains("conflicts"), "{}", merged.message);
    let status = repo_status(&clone).unwrap();
    assert_eq!(status.operation.as_deref(), Some("MERGE"));
    assert!(status.conflicted_count() > 0);
    let conflict = load_conflict_document(&clone, "file.txt").unwrap();
    assert_eq!(conflict.blocks.len(), 1);
    let current = conflict.blocks[0].current.concat();
    let incoming = conflict.blocks[0].incoming.concat();
    assert!(current.contains("clone2"), "{current}");
    assert!(incoming.contains("seed2"), "{incoming}");
    let resolved = resolve_conflict_choice(&fs::read_to_string(clone.join("file.txt")).unwrap(), 0, ConflictChoice::Incoming).unwrap();
    assert_eq!(resolved, "seed2\nother\n");
    resolve_conflict_file(&clone, "file.txt", 0, ConflictChoice::Incoming).unwrap();
    let document = load_conflict_document(&clone, "file.txt").unwrap();
    assert!(document.blocks.is_empty());
    mark_conflict_resolved(&clone, "file.txt").unwrap();
    assert_eq!(repo_status(&clone).unwrap().operation.as_deref(), Some("MERGE"));
    continue_operation(&clone, "MERGE").unwrap();
    let status = repo_status(&clone).unwrap();
    assert!(status.operation.is_none());
    assert!(!status.dirty(), "{:?}", status.entries);
    let merge_head = resolve_commit(&clone, "HEAD").unwrap();
    let details = commit_details(&clone, &merge_head).unwrap();
    assert_eq!(details.node.unwrap().parents.len(), 2);
    assert_eq!(fs::read_to_string(clone.join("file.txt")).unwrap(), "seed2\nother\n");

    write(&seed, "file.txt", "seed3\nother\n");
    commit_all(&seed, "seed three");
    push_current(&seed, None, false).unwrap();
    write(&clone, "file.txt", "clone3\nother\n");
    commit_all(&clone, "clone three");
    fetch(&clone, Some("origin")).unwrap();
    let rebase = pull(&clone, PullMode::Rebase).unwrap();
    assert!(rebase.warning, "{}", rebase.message);
    let status = repo_status(&clone).unwrap();
    assert_eq!(status.operation.as_deref(), Some("REBASE"));
    assert!(status.conflicted_count() > 0);
    assert!(pull(&clone, PullMode::Merge).is_err());
    abort_operation(&clone, "REBASE").unwrap();
    let status = repo_status(&clone).unwrap();
    assert!(status.operation.is_none());
    assert!(!status.dirty());
    assert!(pull(&clone, PullMode::FastForwardOnly).is_err());
    let rejected = push_current(&clone, None, false);
    assert!(rejected.is_err(), "non-fast-forward push must be rejected without force");
    let message = rejected.unwrap_err().to_ascii_lowercase();
    assert!(
        message.contains("rejected") || message.contains("fetch first") || message.contains("non-fast-forward"),
        "{message}"
    );
    assert!(abort_operation(&clone, "UNKNOWN").is_err());
    cleanup(&root);
}

#[test]
fn conflict_parser_handles_diff3_choices_and_edge_cases() {
    let content = "before\r\n<<<<<<< HEAD\r\nours one\r\nours two\r\n||||||| merged common ancestors\r\nbase line\r\n=======\r\ntheirs line\r\n>>>>>>> feature\r\nafter\n";
    let document = parse_conflicts("merge.txt", content);
    assert_eq!(document.blocks.len(), 1);
    let block = &document.blocks[0];
    assert!(block.has_base);
    assert_eq!(block.current.concat(), "ours one\r\nours two\r\n");
    assert_eq!(block.base.concat(), "base line\r\n");
    assert_eq!(block.incoming.concat(), "theirs line\r\n");
    assert_eq!(
        resolve_conflict_choice(content, 0, ConflictChoice::Current).unwrap(),
        "before\r\nours one\r\nours two\r\nafter\n"
    );
    assert_eq!(
        resolve_conflict_choice(content, 0, ConflictChoice::Incoming).unwrap(),
        "before\r\ntheirs line\r\nafter\n"
    );
    assert_eq!(
        resolve_conflict_choice(content, 0, ConflictChoice::Base).unwrap(),
        "before\r\nbase line\r\nafter\n"
    );
    assert_eq!(
        resolve_conflict_choice(content, 0, ConflictChoice::Both).unwrap(),
        "before\r\nours one\r\nours two\r\ntheirs line\r\nafter\n"
    );
    assert!(resolve_conflict_choice(content, 9, ConflictChoice::Current).is_err());

    let without_base = "<<<<<<< HEAD\nleft\n=======\nright\n>>>>>>> other\n";
    let document = parse_conflicts("two.txt", without_base);
    assert_eq!(document.blocks.len(), 1);
    assert!(!document.blocks[0].has_base);
    assert!(resolve_conflict_choice(without_base, 0, ConflictChoice::Base).is_err());
    assert_eq!(
        resolve_conflict_choice(without_base, 0, ConflictChoice::Current).unwrap(),
        "left\n"
    );

    let malformed = "<<<<<<< HEAD\nunclosed\n=======\nright\n";
    assert!(parse_conflicts("bad.txt", malformed).blocks.is_empty());
    let multiple = "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\nplain\n<<<<<<< HEAD\nc\n=======\nd\n>>>>>>> y\n";
    let document = parse_conflicts("multi.txt", multiple);
    assert_eq!(document.blocks.len(), 2);
    let after_first = resolve_conflict_choice(multiple, 0, ConflictChoice::Incoming).unwrap();
    let remaining = parse_conflicts("multi.txt", &after_first);
    assert_eq!(remaining.blocks.len(), 1);
    assert_eq!(remaining.blocks[0].current.concat(), "c\n");
    assert_eq!(remaining.blocks[0].incoming.concat(), "d\n");
}

#[test]
fn worktrees_submodules_lfs_and_repository_discovery() {
    let root = temp_dir("workspace-tools");
    let repo = init_repo(&root);
    write(&repo, "file.txt", "base\n");
    commit_all(&repo, "initial");

    let worktrees = list_worktrees(&repo).unwrap();
    assert_eq!(worktrees.len(), 1);
    assert!(worktrees[0].main);
    assert!(remove_worktree(&repo, &worktrees[0].path, false).is_err());

    let linked = root.join("linked-worktree");
    let created = create_worktree(&repo, &linked, "feature/wt", true).unwrap();
    assert!(created.undo_hint.unwrap().contains("worktree remove"));
    assert!(create_worktree(&repo, &linked, "feature/other", true).is_err());
    let worktrees = list_worktrees(&repo).unwrap();
    assert_eq!(worktrees.len(), 2);
    let linked_info = worktrees.iter().find(|worktree| !worktree.main).unwrap();
    assert_eq!(linked_info.branch.as_deref(), Some("feature/wt"));
    assert_eq!(
        fs::canonicalize(&linked_info.path).unwrap(),
        fs::canonicalize(&linked).unwrap()
    );
    write(&linked, "file.txt", "dirty worktree\n");
    let refused = remove_worktree(&repo, &linked, false).unwrap_err();
    assert!(
        refused.contains("uncommitted") || refused.contains("Could not remove worktree"),
        "{refused}"
    );
    run_git(&linked, &["restore", "."]).unwrap();
    remove_worktree(&repo, &linked, false).unwrap();
    assert!(!linked.exists());
    assert_eq!(list_worktrees(&repo).unwrap().len(), 1);
    assert!(remove_worktree(&repo, &root.join("not-registered"), false).is_err());

    let parsed = parse_worktree_list(
        "worktree C:/main\r\nHEAD 1111111111111111111111111111111111111111\r\nbranch refs/heads/main\r\n\r\nworktree C:/detached\r\nHEAD 2222222222222222222222222222222222222222\r\ndetached\r\nlocked maintenance\r\n",
    );
    assert_eq!(parsed.len(), 2);
    assert!(parsed[0].main);
    assert!(!parsed[1].main);
    assert!(parsed[1].detached);
    assert_eq!(parsed[1].locked.as_deref(), Some("maintenance"));
    assert_eq!(
        parsed[1].head,
        "2222222222222222222222222222222222222222"
    );

    let sub_source = root.join("sub-source");
    fs::create_dir_all(&sub_source).unwrap();
    let template_arg = format!("--template={}", root.join("template").display());
    git(&sub_source, &["init", "-q", "-b", "main", &template_arg]);
    git(&sub_source, &["config", "user.name", "Nova test"]);
    git(&sub_source, &["config", "user.email", "nova@example.invalid"]);
    git(&sub_source, &["config", "commit.gpgsign", "false"]);
    write(&sub_source, "lib.txt", "submodule\n");
    let sub_head = commit_all(&sub_source, "sub initial");
    git(&repo, &["config", "protocol.file.allow", "always"]);
    let sub_url = format!(
        "file:///{}",
        sub_source.to_string_lossy().replace('\\', "/")
    );
    git(
        &repo,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &sub_url,
            "modules/sub",
        ],
    );
    commit_all(&repo, "add submodule");
    let modules = submodule_status(&repo).unwrap();
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].path, "modules/sub");
    assert_eq!(modules[0].oid, sub_head);
    assert!(repo.join("modules/sub/lib.txt").exists());
    assert!(submodule_update(&repo, Some("modules/sub"))
        .unwrap()
        .message
        .contains("modules/sub"));
    assert!(submodule_update(&repo, Some("../escape")).is_err());
    let parsed_modules = parse_submodule_status(
        " 1111111111111111111111111111111111111111 modules/a (heads/main)\r\n+2222222222222222222222222222222222222222 modules/b (v2)\r\nU333333333333333333333333333333333333333 modules/c\r\n",
    );
    assert_eq!(parsed_modules.len(), 3);
    assert_eq!(parsed_modules[0].status, " ");
    assert_eq!(parsed_modules[1].status, "+");
    assert_eq!(parsed_modules[1].describe, "v2");
    assert_eq!(parsed_modules[2].status, "U");

    write(
        &repo,
        ".gitattributes",
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    );
    write(
        &repo,
        "asset.bin",
        "version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 3\n",
    );
    commit_all(&repo, "lfs pointer");
    let lfs = lfs_status(&repo);
    assert!(lfs.uses_lfs);
    assert!(lfs.pointer_files.iter().any(|file| file == "asset.bin"), "{:?}", lfs.pointer_files);
    let warning = lfs_warning(&lfs, "Pull").unwrap();
    assert!(warning.contains("Git LFS"), "{warning}");
    assert!(warning.contains("Pull"), "{warning}");
    let empty = LfsStatus::default();
    assert!(lfs_warning(&empty, "Pull").is_none());

    let nested = root.join("nested");
    fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "-q", "-b", "main", &template_arg]);
    write(&nested, "inside.txt", "nested\n");
    let ignored = root.join("nested/target/ignored-repo");
    fs::create_dir_all(&ignored).unwrap();
    git(&ignored, &["init", "-q", "-b", "main", &template_arg]);
    let discovered = discover_repositories(&[root.clone()]);
    let canonical_repo = fs::canonicalize(&repo).unwrap();
    let canonical_nested = fs::canonicalize(&nested).unwrap();
    assert!(discovered.contains(&canonical_repo), "{discovered:?}");
    assert!(discovered.contains(&canonical_nested), "{discovered:?}");
    assert!(
        !discovered.iter().any(|path| path.ends_with("ignored-repo")),
        "ignored directories must be skipped"
    );
    cleanup(&root);
}

#[test]
fn auth_diagnostics_redact_secrets_and_operation_log_persists() {
    let root = temp_dir("diagnostics");
    let repo = init_repo(&root);
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "initial");
    git(
        &repo,
        &[
            "config",
            "remote.origin.url",
            "https://alice:supersecret@example.com/org/repo.git?token=topsecret",
        ],
    );
    git(
        &repo,
        &["remote", "add", "backup", "git@github.com:org/repo.git"],
    );
    git(
        &repo,
        &["config", "credential.helper", "!f() { echo password=hidden; }; f"],
    );
    let diagnostics = diagnose_auth(&repo).unwrap();
    let origin = diagnostics
        .remotes
        .iter()
        .find(|remote| remote.name == "origin")
        .unwrap();
    assert_eq!(origin.kind, "http");
    assert!(origin.url.contains("https://***@example.com"), "{}", origin.url);
    assert!(origin.url.contains("token=***"), "{}", origin.url);
    for secret in ["alice", "supersecret", "topsecret"] {
        assert!(!origin.url.contains(secret), "{} leaked in {}", secret, origin.url);
    }
    let backup = diagnostics
        .remotes
        .iter()
        .find(|remote| remote.name == "backup")
        .unwrap();
    assert_eq!(backup.kind, "ssh");
    assert_eq!(backup.url, "git@github.com:org/repo.git");
    assert!(
        diagnostics
            .credential_helpers
            .iter()
            .all(|helper| !helper.contains("hidden")),
        "{:?}",
        diagnostics.credential_helpers
    );
    assert!(diagnostics
        .credential_helpers
        .iter()
        .any(|helper| helper.contains("password=***")));

    assert_eq!(
        redact_secret_text("password=secret token=abc keep=yes"),
        "password=*** token=*** keep=yes"
    );
    let (url, kind) =
        redact_remote_url("https://user:pass@example.com/repo.git?access_token=xyz");
    assert_eq!(kind, "http");
    assert!(url.contains("https://***@example.com"), "{url}");
    assert!(url.contains("access_token=***"), "{url}");
    for secret in ["user", "pass", "xyz"] {
        assert!(!url.contains(secret), "{secret} leaked in {url}");
    }
    let (ssh, kind) = redact_remote_url("git@github.com:org/repo.git");
    assert_eq!(kind, "ssh");
    assert_eq!(ssh, "git@github.com:org/repo.git");

    let config_dir = root.join("config");
    fs::create_dir_all(&config_dir).unwrap();
    let mut log = OperationLog::load(Some(&config_dir));
    assert_eq!(log.records.len(), 0);
    log.record(
        &repo,
        "Reset (Hard)",
        "Reset to 1234567890ab",
        Some("Undo reset: git reset --hard abcdef123456".into()),
    );
    log.record(&repo, "Delete branch", "Deleted old-work", None);
    let loaded = OperationLog::load(Some(&config_dir));
    assert_eq!(loaded.records.len(), 2);
    assert_eq!(loaded.records[0].action, "Reset (Hard)");
    assert!(loaded.records[0].undo_hint.as_deref().unwrap().contains("git reset --hard"));
    assert!(!loaded.records[0].time_label().is_empty());
    assert_eq!(loaded.records[1].repo, repo.display().to_string());
    let mut memory = OperationLog::load(None);
    memory.record(&repo, "Fetch", "Fetched all", None);
    assert_eq!(memory.records.len(), 1);
    let mut rolling = OperationLog::load(None);
    for index in 0..205 {
        rolling.record(&repo, "Test", format!("entry {index}"), None);
    }
    assert_eq!(rolling.records.len(), 200);
    assert_eq!(rolling.records.last().unwrap().summary, "entry 204");
    cleanup(&root);
}

fn ui_test_config() -> EditorConfig {
    let mut config = EditorConfig::default();
    config.format_on_save = false;
    config.autosave = false;
    config.backup_history = false;
    config.onboarding_complete = true;
    config.watch_external_files = false;
    config
}

fn collect_shape_text(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(text) => out.push(text.galley.job.text.clone()),
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_shape_text(shape, out);
            }
        }
        _ => {}
    }
}

fn painted_texts(output: &egui::FullOutput) -> String {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_shape_text(&clipped.shape, &mut texts);
    }
    texts.join("\n")
}

fn ui_raw_input() -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(1440.0, 1000.0),
        )),
        ..Default::default()
    }
}

fn render_workbench(editor: &mut EditorApp, ctx: &egui::Context) -> String {
    let raw = ui_raw_input();
    let mut output = ctx.run_ui(raw.clone(), |ui| editor.show_git_workbench_ui(ui.ctx()));
    output.textures_delta.clear();
    output = ctx.run_ui(raw, |ui| editor.show_git_workbench_ui(ui.ctx()));
    output.textures_delta.clear();
    painted_texts(&output)
}

fn render_status_bar(editor: &mut EditorApp, ctx: &egui::Context) -> String {
    let raw = ui_raw_input();
    let mut output = ctx.run_ui(raw.clone(), |ui| {
        ui.horizontal(|ui| {
            let context = ui.ctx().clone();
            editor.show_git_status_buttons(ui, &context);
        });
    });
    output.textures_delta.clear();
    output = ctx.run_ui(raw, |ui| {
        ui.horizontal(|ui| {
            let context = ui.ctx().clone();
            editor.show_git_status_buttons(ui, &context);
        });
    });
    output.textures_delta.clear();
    painted_texts(&output)
}

fn pump_workbench(editor: &mut EditorApp, ctx: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        editor.poll_git_workbench(ctx);
        if !editor.git_workbench_busy() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for Git workbench worker"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn workbench_ui_renders_every_tab_confirmations_and_inline_blame() {
    let root = temp_dir("ui");
    let repo = init_repo(&root);
    write(&repo, "file.txt", "line one\nline two\nline three\n");
    write(&repo, "readme.txt", "hello blame\nsecond blame line\n");
    commit_all(&repo, "Initial feature");
    create_branch(&repo, "feature/demo", Some("HEAD"), false).unwrap();
    create_tag(&repo, "v1.0", None, Some("Release one")).unwrap();
    git(
        &repo,
        &[
            "config",
            "remote.origin.url",
            "https://bob:supersecret@example.com/org/repo.git?token=topsecret",
        ],
    );
    write(&repo, "file.txt", "line one changed\nline two\nline three\n");
    stash_save(&repo, "ui stash sample", false).unwrap();
    write(&repo, "file.txt", "line one dirty\nline two\nline three\n");

    let config_dir = root.join("config");
    fs::create_dir_all(&config_dir).unwrap();
    let active = repo.join("readme.txt");
    let active_content = fs::read_to_string(&active).unwrap();
    let mut editor = EditorApp::new_with_config(
        Some(active),
        active_content,
        String::new(),
        ui_test_config(),
        Some(config_dir.clone()),
    );
    editor.workspace.open(&repo).unwrap();
    let ctx = egui::Context::default();
    editor.open_git_workbench(&ctx);
    pump_workbench(&mut editor, &ctx);

    editor.git_workbench.tab = git_workbench::GitTab::Sync;
    let sync = render_workbench(&mut editor, &ctx);
    for expected in ["Git Workbench", "FETCH & PULL", "PUSH & PUBLISH", "main"] {
        assert!(sync.contains(expected), "Sync tab missing {expected:?}: {sync}");
    }

    editor.git_workbench.tab = git_workbench::GitTab::Changes;
    let changes = render_workbench(&mut editor, &ctx);
    for expected in ["WORKING TREE CHANGES", "file.txt", "Stage", "Discard"] {
        assert!(
            changes.contains(expected),
            "Changes tab missing {expected:?}: {changes}"
        );
    }

    editor.git_workbench.tab = git_workbench::GitTab::Commit;
    let commit = render_workbench(&mut editor, &ctx);
    for expected in [
        "COMMIT STAGED CHANGES",
        "RECENT COMMIT MESSAGES",
        "Initial feature",
        "Commit & push",
        "Templates",
    ] {
        assert!(
            commit.contains(expected),
            "Commit tab missing {expected:?}: {commit}"
        );
    }

    editor.git_workbench.tab = git_workbench::GitTab::Branches;
    let branches = render_workbench(&mut editor, &ctx);
    for expected in ["LOCAL BRANCHES", "feature/demo", "COMPARE WITH BASE", "RENAME BRANCH"] {
        assert!(
            branches.contains(expected),
            "Branches tab missing {expected:?}: {branches}"
        );
    }

    editor.git_workbench.tab = git_workbench::GitTab::Tags;
    let tags = render_workbench(&mut editor, &ctx);
    for expected in ["TAGS", "v1.0", "ANNOTATED", "CREATE TAG"] {
        assert!(tags.contains(expected), "Tags tab missing {expected:?}: {tags}");
    }

    editor.git_workbench.tab = git_workbench::GitTab::Stash;
    let stash = render_workbench(&mut editor, &ctx);
    for expected in ["SAVE STASH", "ui stash sample", "STASH LIST", "Pop"] {
        assert!(stash.contains(expected), "Stash tab missing {expected:?}: {stash}");
    }

    editor.git_workbench.tab = git_workbench::GitTab::History;
    let history = render_workbench(&mut editor, &ctx);
    for expected in [
        "COMMIT GRAPH",
        "Initial feature",
        "BLAME VIEW",
        "LINE & FILE HISTORY",
        "REWRITE & CLEANUP ALTERNATIVES",
        "Reset Hard",
    ] {
        assert!(
            history.contains(expected),
            "History tab missing {expected:?}: {history}"
        );
    }
    editor.queue_workbench_action(
        &ctx,
        git_workbench::WorkAction::CompareBranch("feature/demo".into()),
    );
    pump_workbench(&mut editor, &ctx);
    let compared_history = render_workbench(&mut editor, &ctx);
    for expected in ["merge-base", "vs feature/demo: 0 ahead / 0 behind"] {
        assert!(
            compared_history.contains(expected),
            "Compared history missing {expected:?}: {compared_history}"
        );
    }

    editor.git_workbench.tab = git_workbench::GitTab::Tools;
    let tools = render_workbench(&mut editor, &ctx);
    for expected in [
        "REPOSITORIES OVERVIEW",
        "WORKTREES",
        "SUBMODULES",
        "GIT LFS",
        "CREDENTIALS & SSH DIAGNOSTICS",
        "REPOSITORY OPERATION LOG",
    ] {
        assert!(
            tools.contains(expected),
            "Tools tab missing {expected:?}: {tools}"
        );
    }
    for secret in ["bob", "supersecret", "topsecret"] {
        assert!(!tools.contains(secret), "Tools tab leaked {secret}: {tools}");
    }
    assert!(tools.contains("https://***@example.com"), "{tools}");

    editor.queue_workbench_action(
        &ctx,
        git_workbench::WorkAction::DiscardPath("file.txt".into()),
    );
    let confirmation = render_workbench(&mut editor, &ctx);
    for expected in [
        "Confirm Discard changes",
        "DESTRUCTIVE",
        "file.txt",
        "Discard all changes in file.txt?",
        "Cancel",
    ] {
        assert!(
            confirmation.contains(expected),
            "Confirmation missing {expected:?}: {confirmation}"
        );
    }
    assert!(
        fs::read_to_string(repo.join("file.txt"))
            .unwrap()
            .contains("line one dirty"),
        "destructive action must not execute before confirmation"
    );
    editor.confirm_pending_workbench_action(&ctx);
    pump_workbench(&mut editor, &ctx);
    assert_eq!(
        fs::read_to_string(repo.join("file.txt")).unwrap(),
        "line one\nline two\nline three\n"
    );
    editor.git_workbench.tab = git_workbench::GitTab::Tools;
    let tools_after = render_workbench(&mut editor, &ctx);
    assert!(tools_after.contains("Discard"), "{tools_after}");
    assert!(tools_after.contains("Copy hint"), "{tools_after}");
    let persisted = OperationLog::load(Some(&config_dir));
    assert!(
        persisted
            .records
            .iter()
            .any(|record| record.action == "Discard" && record.summary.contains("file.txt")),
        "discard was not recorded: {:?}",
        persisted.records
    );

    editor.queue_workbench_action(&ctx, git_workbench::WorkAction::Abort("REBASE".into()));
    let abort_confirmation = render_workbench(&mut editor, &ctx);
    for expected in [
        "Confirm Abort operation",
        "DESTRUCTIVE",
        "Abort the in-progress REBASE operation?",
    ] {
        assert!(
            abort_confirmation.contains(expected),
            "Abort confirmation missing {expected:?}: {abort_confirmation}"
        );
    }
    editor.cancel_pending_workbench_action();

    let mut found_blame = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        editor.poll_git_workbench(&ctx);
        editor.poll_git_overview(&ctx);
        let status_text = render_status_bar(&mut editor, &ctx);
        if status_text.contains("Nova test") && status_text.contains("Initial feature") {
            found_blame = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(found_blame, "inline blame did not render in the status bar");
    cleanup(&root);
}

