//! The page as data: what a program that wraps the CLI is answered with when
//! it asks, beside the text a model reads.

use super::*;

const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>Shop</title>
    <button onclick="document.title='Bought'">Buy</button>
    <a href="/next">Go onward</a>"#;

/// A command run as the daemon runs it for a caller that asked for the page as data.
async fn detailed(session: &mut Session, name: &str, args: Value) -> Outcome {
    let command = crate::api::command::find(name).expect("a catalogued command");
    let acting = command.acts(&args);
    session.perform(command.name, command.changing, acting, command.run, args, true).await
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_answers_an_action_with_its_tab_and_every_ref_of_the_state() {
    let address = serve(PAGE.to_owned());
    on_page(address, async |session, opened| {
        assert!(opened.page.is_none() && opened.code.is_none(), "data is for the caller that asks");
        let looked = detailed(session, "snapshot", json!({})).await;
        let page = looked.page.expect("the page as data");
        assert_eq!(page.tab.as_deref(), Some("t1"));
        assert_eq!(page.url, Some(format!("http://{address}/")));
        assert_eq!(page.title.as_deref(), Some("Shop"));
        let elements = page.elements.expect("a snapshot captures the state");
        let named: Vec<(&str, &str)> =
            elements.iter().map(|element| (element.role.as_str(), element.name.as_str())).collect();
        assert_eq!(named, [("button", "Buy"), ("link", "Go onward")]);
        for element in &elements {
            assert!(
                looked.output.contains(&element.reference),
                "{} is not in {}",
                element.reference,
                looked.output
            );
        }
        assert!(page.files.is_empty(), "{:?}", page.files);

        // A ref taken from the data acts, and the state the action printed
        // only the changes of still comes with every ref the page holds.
        let clicked = detailed(session, "click", json!({ "ref": elements[0].reference })).await;
        assert!(clicked.ok, "{}", clicked.output);
        let page = clicked.page.expect("the page as data");
        assert_eq!(page.title.as_deref(), Some("Bought"));
        let after: Vec<&str> =
            page.elements.as_ref().unwrap().iter().map(|element| element.reference.as_str()).collect();
        assert_eq!(after, [elements[0].reference.as_str(), elements[1].reference.as_str()]);

        let read = detailed(session, "eval", json!({ "expression": "1 + 1" })).await;
        let page = read.page.expect("the page as data");
        assert!(page.elements.is_none(), "a command that captured no state names no refs");
        assert_eq!(page.tab.as_deref(), Some("t1"));

        let shot = detailed(session, "screenshot", json!({})).await;
        assert!(shot.ok, "{}", shot.output);
        let files = shot.page.expect("the page as data").files;
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].is_absolute() && files[0].is_file(), "{files:?}");
        assert!(shot.output.contains(&files[0].display().to_string()), "{}", shot.output);
    })
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_names_why_a_command_failed_and_gives_the_page_to_go_on_with() {
    let address = serve(PAGE.to_owned());
    on_page_with(
        address,
        |settings| settings.sites = vec!["example.test".into()],
        async |session, _| {
            let missed = detailed(session, "hover", json!({ "ref": "No such control" })).await;
            assert!(!missed.ok, "{}", missed.output);
            assert_eq!(
                (missed.error.as_deref(), missed.code.as_deref()),
                (Some("tool"), Some("element-not-found"))
            );
            let page = missed.page.expect("the page as data");
            assert!(missed.output.contains("Page now."), "{}", missed.output);
            assert_eq!(
                page.elements.map(|elements| elements.len()),
                Some(2),
                "the refs of the page it ends with"
            );
            assert_eq!(page.url, Some(format!("http://{address}/")));

            let stale = detailed(session, "hover", json!({ "ref": "@e1.1" })).await;
            assert_eq!(stale.code.as_deref(), Some("element-not-found"), "{}", stale.output);

            let outside = detailed(session, "click", json!({ "ref": "Buy" })).await;
            assert_eq!(
                (outside.error.as_deref(), outside.code.as_deref()),
                (Some("tool"), Some("site-not-allowed")),
                "{}",
                outside.output
            );
        },
    )
    .await;
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn real_chrome_lists_a_finished_download_among_the_files() {
    let address = serve(
        r#"<!doctype html><meta charset=utf-8><title>t</title>
        <a download="report.csv" href="data:text/csv,name,price%0AWidget,3">Download CSV</a>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let downloads = session.settings().downloads.clone();
        let click = detailed(session, "click", json!({ "ref": "Download CSV" })).await;
        assert!(click.ok, "{}", click.output);
        let after = detailed(session, "wait", json!({ "seconds": 1.5 })).await;
        let files: Vec<_> =
            [click, after].into_iter().flat_map(|answered| answered.page.unwrap().files).collect();
        assert_eq!(files, [downloads.join("report.csv")]);
    })
    .await;
}
