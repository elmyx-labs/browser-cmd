//! A command's result as data, for a program that wraps the CLI and asked for it.

use crate::session::{Element, Page, Session};

impl Session {
    /// The active tab and where the browser says it is, every ref of the state
    /// the command `captured`, and the files it saved.
    pub(super) async fn page(&mut self, captured: bool) -> Page {
        let tab = self.book.active.clone();
        let info = match &tab {
            Some(tab) => tab.info().await.ok(),
            None => None,
        };
        let (url, title) = info.map(|info| (info.url, info.title)).unzip();
        let elements = captured.then(|| {
            let shown = self.document.refs.references().into_iter();
            shown
                .map(|shown| Element {
                    reference: format!("@{}", shown.handle),
                    role: shown.role,
                    name: shown.name,
                })
                .collect()
        });
        Page {
            tab: tab.and_then(|tab| Some(self.book.registry.of(&tab.target)?.name())),
            url,
            title,
            elements,
            files: self.output.saved.take(),
        }
    }
}
