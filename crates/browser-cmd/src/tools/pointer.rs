//! The pointer: clicking, hovering and dragging.

use serde_json::Value;

use crate::chrome::tab::Tab;
use crate::session::{Session, after};
use crate::tools::aim::{covered_by, point};
use crate::tools::args::{Target, args, parse};
use crate::tools::submission::{Submit, guard_submission};
use crate::{Error, Result};

pub(crate) async fn click(session: &mut Session, args: Value) -> Result<String> {
    let args = args!(
        args,
        Args {
            #[serde(flatten)]
            target: Target,
            #[serde(default)]
            double: bool,
            /// A right-button click, to open a page's own context menu.
            #[serde(default)]
            right: bool,
            /// Send the same form a second time on purpose.
            #[serde(default)]
            again: bool,
        }
    );
    args.target.validate()?;
    let tab = session.current().await?;
    if let Some(reference) = args.target.r#ref.as_deref()
        && crate::page::snapshot::is_handle(reference)
    {
        session.node(reference)?;
    }
    if session.hand.may_wander() {
        let (width, height) = crate::page::view::viewport(&mut session.document.world, &tab).await?;
        session.hand.wander(&tab, width, height).await?;
    }
    // A live page can move the target out from under the pointer while it
    // travels: it is aimed at once more, where it is now, and refused when it
    // is not there the second time either.
    let mut under = None;
    let ((x, y), node) = loop {
        let cover = match (arrive(session, &tab, &args.target).await, &under) {
            (Ok((at, node, None)), _) => break (at, node),
            (Ok((_, _, Some(cover))), _) => cover,
            (Err(Error::Tool(_)), Some(cover)) => String::clone(cover),
            (Err(error), _) => return Err(error),
        };
        if under.is_some() {
            return Err(Error::Tool(format!(
                "the target moved before the click landed — {cover} is under the cursor now, and \
                 nothing was clicked"
            )));
        }
        under = Some(cover);
    };
    if args.right {
        session.hand.secondary(&tab, x, y).await?;
    } else {
        // All targeting and cover checks succeeded. Reserve immediately
        // before dispatch; a failed aim must not count as a submission.
        guard_submission(session, &tab, Submit::Click { node, at: (x, y) }, args.again).await?;
        session.hand.press(&tab, x, y, if args.double { 2 } else { 1 }).await?;
    }
    session.hand.think().await;
    let did = if args.right {
        "Right-clicked"
    } else if args.double {
        "Double-clicked"
    } else {
        "Clicked"
    };
    after(session, &tab, did).await
}

/// The pointer brought to the target: where, the node a ref names, and what
/// is under the pointer instead of that node once it arrived — a point (x, y)
/// names nothing to confirm against.
async fn arrive(
    session: &mut Session,
    tab: &Tab,
    target: &Target,
) -> Result<((f64, f64), Option<i64>, Option<String>)> {
    let (x, y) = point(session, tab, target, "click").await?;
    let node = target.r#ref.as_deref().and_then(|reference| session.node(reference).ok());
    session.hand.prepare_press(tab, x, y).await?;
    let cover = match node {
        Some(node) => covered_by(session, tab, node, x, y).await?,
        None => None,
    };
    Ok(((x, y), node, cover))
}

pub(crate) async fn hover(session: &mut Session, args: Value) -> Result<String> {
    let target: Target = parse(args)?;
    target.validate()?;
    let tab = session.current().await?;
    let (x, y) = point(session, &tab, &target, "hover over").await?;
    session.hand.move_to(&tab, x, y).await?;
    session.hand.pause(crate::input::hand::tempo::BETWEEN_MOVES).await;
    after(session, &tab, "Hovered").await
}

pub(crate) async fn drag(session: &mut Session, args: Value) -> Result<String> {
    let args = args!(args, Args { from: Target, to: Target });
    args.from.validate()?;
    args.to.validate()?;
    let tab = session.current().await?;
    let from = point(session, &tab, &args.from, "drag").await?;
    let mut to = point(session, &tab, &args.to, "drag to").await?;
    // Only a drag between elements can be a reorder. Coordinates are exact.
    if args.from.r#ref.is_some()
        && let Some(target) = args.to.r#ref.as_deref().and_then(|name| session.node(name).ok())
    {
        let drop = session
            .document
            .world
            .call_on(
                &tab,
                target,
                crate::page::js::REORDER_DROP,
                vec![serde_json::json!(from), serde_json::json!(to)],
            )
            .await?;
        if let (Some(x), Some(y)) = (drop[0].as_f64(), drop[1].as_f64()) {
            to = (x, y);
        }
    }
    session.hand.drag(&tab, from, to).await?;
    session.hand.think().await;
    let name = |target: &Target, (x, y): (f64, f64)| {
        target.r#ref.clone().unwrap_or_else(|| format!("{x:.0}, {y:.0}"))
    };
    after(session, &tab, &format!("Dragged {} to {}", name(&args.from, from), name(&args.to, to))).await
}
