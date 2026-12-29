//! Read-only prices for the two automated shop plan editors.
use crate::{
    codec::Codec,
    public_profile::{native::Port, Current, SourceStatus},
    transport::{Effect, Packet, RequestSpec},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

mod offers;
pub use offers::{Offer, OfferItem, OfferKind, ShopKind};
type Result<T> = std::result::Result<T, String>;

fn bad() -> String {
    "货架回包不完整或当前角色已变化".into()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    pub current: Current,
    pub shop: ShopKind,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub current: Current,
    pub sources: Vec<SourceStatus>,
    pub shop_offers: Vec<Offer>,
    pub shop_server_time: Option<u32>,
}

fn decode(packet: &Packet, command: u16) -> Result<Value> {
    let decoded = Codec::bundled()
        .map_err(|_| bad())?
        .decode(command, &packet.body)
        .map_err(|_| bad())?;
    if packet.command != command
        || !decoded.tail.is_empty()
        || !packet.tail.is_empty()
        || packet.data.as_ref() != Some(&decoded.data)
    {
        return Err(bad());
    }
    Ok(decoded.data)
}

async fn read_page(port: &Port<'_>, command: u16, page: Option<u32>) -> Result<(u64, Value)> {
    port.identity().await?;
    let body = page.map_or_else(|| json!({}), |id| json!({"type":id}));
    let packet = port
        .session
        .request(
            Codec::bundled().map_err(|_| bad())?,
            RequestSpec {
                command,
                expected: command,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(6),
            },
            &body,
            &port.cancel,
        )
        .await
        .map_err(|e| e.to_string())?;
    let value = decode(&packet, command)?;
    if page.is_some_and(|id| value["type"] != id) {
        return Err(bad());
    }
    port.identity().await?;
    Ok((packet.sequence, value))
}

pub(crate) async fn query(port: &Port<'_>, shop: ShopKind) -> Result<Snapshot> {
    let owner = port.session.native_role_sequence();
    let floor = port
        .session
        .sealed_read_cache(&port.cancel)
        .await
        .map_err(|_| bad())?
        .last()
        .map_or(0, |packet| packet.sequence);
    let mut pages = Vec::new();
    let mut observed = Vec::new();
    for (command, page) in shop.specs() {
        let (sequence, value) = read_page(port, command, page).await?;
        observed.push((sequence, command));
        pages.push((command, page, value));
    }
    let now = tokio::select! {
        biased;
        _ = port.cancel.cancelled() => return Err(bad()),
        time = port.session.server_time() => time.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0),
    };
    let shop_offers = offers::project(shop, &pages, now)?;
    // Wait once for late duplicate quotes or refreshes, then validate the whole
    // window including every page, role switch and inventory refresh signal.
    tokio::select! {
        biased;
        _ = port.cancel.cancelled() => return Err(bad()),
        _ = tokio::time::sleep(Duration::from_millis(250)) => {}
    }
    let sealed = port
        .session
        .sealed_read_cache(&port.cancel)
        .await
        .map_err(|_| bad())?;
    offers::confirm_window(floor, &sealed, &observed)?;
    port.identity().await?;
    if owner != port.session.native_role_sequence() {
        return Err(bad());
    }
    let title = if shop == ShopKind::Blackshop {
        "黑市货架"
    } else {
        "兑换商店"
    };
    Ok(Snapshot {
        current: port.current.clone(),
        sources: vec![SourceStatus {
            name: title.into(),
            ok: true,
            returned: shop_offers.len(),
            error: None,
        }],
        shop_offers,
        shop_server_time: now,
    })
}
