//! Reordering controls that choose before or after by the midpoint.
use super::*;

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn drag_between_aligned_handles_crosses_the_midpoint_in_either_direction() {
    let address = serve(
        r#"<!doctype html>
        <style>
          body { margin: 0 }
          main { display: flex; flex-direction: column; gap: 12px }
          button { cursor: grab; width: 40px; height: 32px; border: 0; padding: 0 }
        </style>
        <main role="list"><div role="listitem"><button>A</button></div><div role="listitem"><button>B</button></div></main>
        <script>
          const list = document.querySelector('main');
          let held;
          list.onmousedown = e => { held = e.target; e.preventDefault() };
          document.onmouseup = e => {
            if (!held) return;
            const target = e.target;
            if (target !== held && target.matches('button')) {
              const box = target.getBoundingClientRect();
              const before = list.style.flexDirection === 'row'
                ? e.clientX < box.left + box.width / 2
                : e.clientY < box.top + box.height / 2;
              if (before) target.parentElement.before(held.parentElement);
              else target.parentElement.after(held.parentElement);
            }
            held = null;
          };
        </script>"#
            .to_owned(),
    );
    let orders = on_page(address, async |session, _| {
        let mut orders = Vec::new();
        for direction in ["column", "row"] {
            let layout = format!("document.querySelector('main').style.flexDirection='{direction}'");
            session.execute("eval", json!({ "expression": layout })).await;
            for _ in 0..4 {
                let dragged = session.execute("drag", json!({"from":{"ref":"A"},"to":{"ref":"B"}})).await;
                assert!(dragged.ok, "{}", dragged.output);
                let read = session
                    .execute("eval", json!({ "expression": "document.querySelector('main').textContent" }))
                    .await;
                orders.push(
                    read.output.lines().find_map(|line| serde_json::from_str::<String>(line).ok()).unwrap(),
                );
            }
        }
        orders
    })
    .await;
    assert_eq!(orders, ["BA", "AB", "BA", "AB", "BA", "AB", "BA", "AB"]);
}

#[tokio::test]
#[ignore = "requires installed Chrome; run with --include-ignored"]
async fn drag_does_not_shift_sliders_drop_zones_or_handles_in_different_lists() {
    let address = serve(
        r#"<!doctype html>
        <style>
          body, ol { margin: 0; padding: 0 }
          li { display: block }
          button { width: 40px; height: 32px; border: 0; padding: 0; cursor: grab; display: block }
        </style>
        <ol><li><button>A</button></li><li><button>B</button></li></ol>
        <ol><li><button>C</button></li></ol>"#
            .to_owned(),
    );
    on_page(address, async |session, _| {
        let tab = session.current().await.unwrap();
        for (setup, target, y, shifted) in [
            ("", "B", 48, true),
            ("", "C", 80, false),
            ("b.style.cursor='auto'", "B", 48, false),
            ("b.style.cursor='grab'; b.setAttribute('role','slider')", "B", 48, false),
        ] {
            let node = session.node(target).unwrap();
            let script = format!("var b = document.querySelectorAll('button')[1]; {setup}");
            session.document.world.evaluate(&tab, &script).await.unwrap();
            let drop = session
                .document
                .world
                .call_on(&tab, node, crate::page::js::REORDER_DROP, vec![json!([20, 16]), json!([20, y])])
                .await
                .unwrap();
            assert_eq!(drop.is_array(), shifted, "{target} {setup}: {drop}");
        }
    })
    .await;
}
