use super::*;

fn setup(ctx: TestContext) -> TestContext {
    run(&ctx.dir, &["git", "checkout", "-b", "merged"]);
    run(&ctx.dir, &["git", "checkout", "-b", "unmerged"]);
    commit(&ctx.dir, "first commit", "");
    run(&ctx.dir, &["git", "checkout", "main"]);
    ctx
}

#[test]
pub(crate) fn discard_branch_confirm_prompt() {
    let ctx = setup_clone!();
    run(&ctx.dir, &["git", "branch", "asd"]);
    snapshot!(ctx, "YjK");
}

#[test]
pub(crate) fn discard_branch_yes() {
    let ctx = setup_clone!();
    run(&ctx.dir, &["git", "branch", "asd"]);
    snapshot!(ctx, "YjKy");
}

#[test]
pub(crate) fn discard_branch_no() {
    let ctx = setup_clone!();
    run(&ctx.dir, &["git", "branch", "asd"]);
    snapshot!(ctx, "YjKn");
}

#[test]
pub(crate) fn discard_untracked_file() {
    let ctx = setup_clone!();
    run(&ctx.dir, &["touch", "some-file"]);
    snapshot!(ctx, "jjKy");
}

#[test]
pub(crate) fn discard_selected_untracked_files() {
    let mut ctx = setup_clone!();
    run(&ctx.dir, &["touch", "file-a", "file-b", "file-c"]);

    let mut app = ctx.init_app();
    ctx.update(&mut app, keys("jj<ctrl+space>jKy"));

    assert_eq!(run(&ctx.dir, &["git", "status", "--short"]), "?? file-c\n");
}

#[test]
pub(crate) fn discard_prompt_keeps_selected_range_visible() {
    let ctx = setup_clone!();
    run(&ctx.dir, &["touch", "file-a", "file-b", "file-c"]);

    snapshot!(ctx, "jj<ctrl+space>jK");
}

#[test]
pub(crate) fn discard_untracked_staged_file() {
    let ctx = setup_clone!();
    run(&ctx.dir, &["touch", "some-file"]);
    run(&ctx.dir, &["git", "add", "some-file"]);
    snapshot!(ctx, "jsjKy");
}

#[test]
pub(crate) fn discard_staged_file_while_unstaged_changes() {
    let ctx = setup_clone!();

    // added staged
    fs::write(ctx.dir.join("initial-file"), "added\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);

    // modified unstaged
    fs::write(ctx.dir.join("initial-file"), "modified\n").unwrap();

    snapshot!(ctx, "jj<tab>jjj<tab>Ky");
}

#[test]
pub(crate) fn discard_selected_staged_files() {
    let mut ctx = setup_clone!();
    run(&ctx.dir, &["touch", "file-a", "file-b", "file-c"]);
    run(&ctx.dir, &["git", "add", "file-a", "file-b", "file-c"]);

    let mut app = ctx.init_app();
    ctx.update(&mut app, keys("jj<ctrl+space>jKy"));

    assert_eq!(run(&ctx.dir, &["git", "status", "--short"]), "A  file-c\n");
}

#[test]
pub(crate) fn discard_staged_hunk_while_unstaged_changes() {
    let ctx = setup_clone!();

    // added staged
    fs::write(ctx.dir.join("initial-file"), "added\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);

    // modified unstaged
    fs::write(ctx.dir.join("initial-file"), "modified\n").unwrap();

    snapshot!(ctx, "jj<tab>jjj<tab>jKy");
}

#[test]
pub(crate) fn discard_staged_line_while_unstaged_changes() {
    let ctx = setup_clone!();

    // added staged
    fs::write(ctx.dir.join("initial-file"), "added\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);

    // modified unstaged
    fs::write(ctx.dir.join("initial-file"), "modified\n").unwrap();

    snapshot!(ctx, "jj<tab>jjj<tab>j<ctrl+j>Ky");
}

#[test]
pub(crate) fn discard_file_move() {
    let ctx = setup_clone!();
    commit(&ctx.dir, "new-file", "hello");
    run(&ctx.dir, &["git", "mv", "new-file", "moved-file"]);

    snapshot!(ctx, "jjKy");
}

#[test]
pub(crate) fn discard_unstaged_delta() {
    let ctx = setup_clone!();
    commit(&ctx.dir, "file-one", "FOO\nBAR\n");
    fs::write(ctx.dir.join("file-one"), "blahonga\n").unwrap();
    snapshot!(ctx, "jjKy");
}

#[test]
pub(crate) fn discard_selected_unstaged_files() {
    let mut ctx = setup_clone!();
    commit(&ctx.dir, "file-a", "base\n");
    commit(&ctx.dir, "file-b", "base\n");
    commit(&ctx.dir, "file-c", "base\n");
    fs::write(ctx.dir.join("file-a"), "changed\n").unwrap();
    fs::write(ctx.dir.join("file-b"), "changed\n").unwrap();
    fs::write(ctx.dir.join("file-c"), "changed\n").unwrap();

    let mut app = ctx.init_app();
    ctx.update(&mut app, keys("jj<ctrl+space>jKy"));

    assert_eq!(run(&ctx.dir, &["git", "diff", "--name-only"]), "file-c\n");
}

#[test]
pub(crate) fn discard_unstaged_hunk() {
    let ctx = setup_clone!();
    commit(&ctx.dir, "file-one", "FOO\nBAR\n");
    fs::write(ctx.dir.join("file-one"), "blahonga\n").unwrap();
    snapshot!(ctx, "jj<tab>jKy");
}

#[test]
pub(crate) fn discard_unstaged_line() {
    let ctx = setup_clone!();
    commit(&ctx.dir, "file-one", "FOO\nBAR\n");
    fs::write(ctx.dir.join("file-one"), "blahonga\n").unwrap();
    snapshot!(ctx, "jj<tab>j<ctrl+j>Ky<ctrl+j><ctrl+j>Ky");
}

#[test]
fn branch_selected_confirm() {
    snapshot!(setup(setup_clone!()), "YjjK");
}

#[test]
fn branch_selected() {
    snapshot!(setup(setup_clone!()), "YjjKy");
}

#[test]
fn unmerged_branch_selected_unmerged_confirm() {
    snapshot!(setup(setup_clone!()), "YjjjKy");
}

#[test]
fn unmerged_branch_selected() {
    snapshot!(setup(setup_clone!()), "YjjjKyy");
}

fn setup_unmerged(ctx: TestContext) -> TestContext {
    commit(&ctx.dir, "file-a", "base\n");
    commit(&ctx.dir, "file-b", "base\n");
    run(&ctx.dir, &["git", "checkout", "-b", "other"]);
    commit(&ctx.dir, "file-a", "theirs\n");
    commit(&ctx.dir, "file-b", "theirs\n");
    run(&ctx.dir, &["git", "checkout", "main"]);
    commit(&ctx.dir, "file-a", "ours\n");
    commit(&ctx.dir, "file-b", "ours\n");
    run_ignore_status(&ctx.dir, &["git", "merge", "other"]);
    ctx
}

#[test]
fn discard_unmerged_file() {
    let mut ctx = setup_unmerged(setup_clone!());
    let mut app = ctx.init_app();
    ctx.update(&mut app, keys("jjKy"));
    assert_eq!(run(&ctx.dir, &["git", "status", "--short"]), "UU file-b\n");
    assert_eq!(
        fs::read_to_string(ctx.dir.join("file-a")).unwrap(),
        "ours\n"
    );
}

#[test]
fn discard_selected_unmerged_files() {
    let mut ctx = setup_unmerged(setup_clone!());
    let mut app = ctx.init_app();
    ctx.update(&mut app, keys("jj<ctrl+space>jKy"));
    assert_eq!(run(&ctx.dir, &["git", "status", "--short"]), "");
    for path in ["file-a", "file-b"] {
        assert_eq!(fs::read_to_string(ctx.dir.join(path)).unwrap(), "ours\n");
    }
}
