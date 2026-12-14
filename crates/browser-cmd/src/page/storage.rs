//! A document's localStorage: read where a tab stands, and written for
//! origins from a tab that goes to each for nothing else.

use serde_json::{Value, json};

use crate::chrome::tab::Tab;
use crate::page::js::{LOCAL_STORAGE, SET_LOCAL_STORAGE};
use crate::page::navigation::{Landing, navigate};
use crate::page::world::World;
use crate::settings::Waits;
use crate::{Error, Result};

/// The origin the tab's document has and its localStorage as `{name, value}`
/// entries; none for a document with no storage of its own.
pub(crate) async fn entries(tab: &Tab) -> Option<(String, Vec<Value>)> {
    let read = World::new().call(tab, LOCAL_STORAGE, Vec::new()).await.ok()?;
    Some((read["origin"].as_str()?.to_owned(), read["entries"].as_array()?.clone()))
}

/// Put each origin's entries into its localStorage from `tab`, which is spent
/// on it: the browser itself answers every address the tab asks for from now
/// on with an empty page, so no site is asked anything, and the entries are
/// there before a tab first loads the origin.
pub(crate) async fn seed(tab: &Tab, origins: &[(&str, &[Value])], waits: &Waits) -> Result<()> {
    tab.cdp.events().answer_blank(&tab.session);
    tab.call("Fetch.enable", json!({})).await?;
    for (origin, entries) in origins {
        let stored = match navigate(tab, origin, waits.navigate).await? {
            Landing::Committed => store(tab, entries, waits).await?,
            Landing::Failed(_) | Landing::NoAnswer => Value::Null,
        };
        if stored.as_str() != Some(origin) {
            return Err(Error::Tool(format!("could not stand at {origin} to restore its localStorage")));
        }
    }
    Ok(())
}

/// Store the entries in the document the tab has come to, once it has done
/// loading, and answer with its origin.
async fn store(tab: &Tab, entries: &[Value], waits: &Waits) -> Result<Value> {
    let until = tokio::time::Instant::now() + waits.settle;
    loop {
        match World::new().call(tab, SET_LOCAL_STORAGE, vec![json!(entries)]).await {
            Err(Error::DocumentChanged) if tokio::time::Instant::now() < until => {
                tokio::time::sleep(waits.poll).await;
            }
            stored => return stored,
        }
    }
}
