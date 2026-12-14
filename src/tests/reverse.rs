use super::*;

fn snapshot_with_file(snapshot_name: &str, mut ctx: TestContext, filename: &str, keys_input: &str) {
    let before = fs::read_to_string(ctx.dir.join(filename)).unwrap();

    let mut app = ctx.init_app();
    ctx.update(&mut app, keys(keys_input));

    let after = fs::read_to_string(ctx.dir.join(filename)).unwrap();

    let mut out = ctx.redact_buffer();
    out.push_str("\n\n[file before]\n");
    out.push_str(&before);
    out.push_str("\n[file after]\n");
    out.push_str(&after);

    insta::assert_snapshot!(snapshot_name, out);
}

fn setup(ctx: TestContext) -> TestContext {
    commit(&ctx.dir, "file-one", "FOO\nBAR\nBAZ\n");
    fs::write(ctx.dir.join("file-one"), "blahonga\nBAR\nBAZ\n").unwrap();
    ctx
}

#[test]
pub(crate) fn reverse_unstaged_delta() {
    let ctx = setup(setup_clone!());
    let snapshot_name = function_name!().rsplit("::").next().unwrap();
    snapshot_with_file(snapshot_name, ctx, "file-one", "jjvy");
}

#[test]
pub(crate) fn reverse_unstaged_hunk() {
    let ctx = setup(setup_clone!());
    let snapshot_name = function_name!().rsplit("::").next().unwrap();
    snapshot_with_file(snapshot_name, ctx, "file-one", "jj<tab>jvy");
}

#[test]
pub(crate) fn reverse_unstaged_line() {
    let ctx = setup(setup_clone!());
    let snapshot_name = function_name!().rsplit("::").next().unwrap();
    snapshot_with_file(snapshot_name, ctx, "file-one", "jj<tab>j<ctrl+j>vy");
}

#[test]
pub(crate) fn reverse_staged_delta() {
    let ctx = setup_staged(setup_clone!());
    let snapshot_name = function_name!().rsplit("::").next().unwrap();
    snapshot_with_file(snapshot_name, ctx, "file-one", "jjvy");
}

#[test]
pub(crate) fn reverse_staged_hunk() {
    let ctx = setup_staged(setup_clone!());
    let snapshot_name = function_name!().rsplit("::").next().unwrap();
    snapshot_with_file(snapshot_name, ctx, "file-one", "jj<tab>jvy");
}

#[test]
pub(crate) fn reverse_staged_line() {
    let ctx = setup_staged(setup_clone!());
    let snapshot_name = function_name!().rsplit("::").next().unwrap();
    snapshot_with_file(snapshot_name, ctx, "file-one", "jj<tab>j<ctrl+j>vy");
}

#[test]
fn reverse_confirm_prompt() {
    let ctx = setup(setup_clone!());
    let snapshot_name = function_name!().rsplit("::").next().unwrap();
    snapshot_with_file(snapshot_name, ctx, "file-one", "jjv");
}

#[test]
fn reverse_cancel_preserves_changes() {
    for staged in [false, true] {
        for target_keys in ["jjv", "jj<tab>jv", "jj<tab>j<ctrl+j>v"] {
            for cancel_key in ["n", "<esc>", "<ctrl+c>"] {
                let ctx = setup_clone!();
                let mut ctx = if staged {
                    setup_staged(ctx)
                } else {
                    setup(ctx)
                };
                let before = fs::read(ctx.dir.join("file-one")).unwrap();
                let index_before = run(&ctx.dir, &["git", "diff", "--cached"]);
                let mut app = ctx.init_app();

                ctx.update(&mut app, keys(&format!("{target_keys}{cancel_key}")));

                assert_eq!(fs::read(ctx.dir.join("file-one")).unwrap(), before);
                assert_eq!(run(&ctx.dir, &["git", "diff", "--cached"]), index_before);
            }
        }
    }
}

fn setup_staged(ctx: TestContext) -> TestContext {
    commit(&ctx.dir, "file-one", "FOO\nBAR\nBAZ\n");
    fs::write(ctx.dir.join("file-one"), "blahonga\nBAR\nBAZ\n").unwrap();
    run(&ctx.dir, &["git", "add", "file-one"]);
    ctx
}
