//! Text typed from a variable or a file: it reaches the field and no answer shows it.

use super::*;

const SECRET: &str = "s3cr3t-token-91";

/// A plain text field, which the page state echoes, and a page that says
/// whether it was given the secret without repeating it.
const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>Sign in</title>
    <input aria-label="Token" oninput="out.textContent = this.value === 's3cr3t' + '-token-91' ? 'token accepted' : 'token wrong'">
    <button>Go</button><p id=out>no token</p>"#;

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_types_a_secret_that_no_answer_shows() {
    on_page(serve(PAGE.to_owned()), async |session, _| {
        let typed =
            session.execute("type", json!({"ref":"Token", "text":SECRET, "secret":"API_TOKEN"})).await;
        assert!(typed.ok, "{}", typed.output);
        assert!(typed.output.starts_with("Typed 15 characters from API_TOKEN."), "{}", typed.output);
        assert!(typed.output.contains("token accepted"), "the field took it: {}", typed.output);
        assert!(!typed.output.contains(SECRET), "{}", typed.output);

        let seen = session.execute("snapshot", json!({"full":true})).await;
        assert!(seen.output.contains("[typed from API_TOKEN]"), "the field echoes it: {}", seen.output);
        assert!(!seen.output.contains(SECRET), "{}", seen.output);
        let read =
            session.execute("eval", json!({"expression":"document.querySelector('input').value"})).await;
        assert!(read.ok && !read.output.contains(SECRET), "{}", read.output);

        let refused = session.execute("type", json!({"ref":"Go", "text":SECRET, "secret":"API_TOKEN"})).await;
        assert!(!refused.ok && !refused.output.contains(SECRET), "{}", refused.output);
    })
    .await;
}
