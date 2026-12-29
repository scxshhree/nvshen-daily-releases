//! Child of original free_rewards::task_rewards, reusing its complete row validator.
use super::*;
use crate::{codec::Codec, transport::Packet};

pub(crate) fn dispatch_planner_row(codec: &Codec, packet: &Packet) -> Result<Value, String> {
    if packet.command != 10400 {
        return Err("The dispatch daily snapshot is not the original10400 response".into());
    }
    let bundled = Codec::bundled().map_err(|error| error.to_string())?;
    for command in ["10400"] {
        if serde_json::to_value(codec.schema.send.get(command)).ok()
            != serde_json::to_value(bundled.schema.send.get(command)).ok()
            || serde_json::to_value(codec.schema.recv.get(command)).ok()
                != serde_json::to_value(bundled.schema.recv.get(command)).ok()
        {
            return Err("The original daily response schema changed".into());
        }
    }
    let value = crate::economic_resources::complete_native_packet(codec, packet)
        .map_err(|_| "The original daily response is incomplete")?;
    let rows = state(value.clone(), false)?;
    let row = rows.get(&90020).ok_or("The original daily list does not contain dispatch90020")?;
    if row.finish > 2 || row.progress.len() != 1 {
        return Err("The original dispatch daily progress is missing, duplicated or invalid".into());
    }
    let counter = &row.progress[0];
    if counter.target_val == 0 || row.finish == 0 && counter.value >= counter.target_val {
        return Err("The original dispatch daily completion is inconsistent".into());
    }
    Ok(json!({
        "finish":row.finish,
        "progress":[{"value":counter.value,"target":counter.target_val}]
    }))
}

#[cfg(all(test, windows))]
#[path = "dispatch_read_daily_tests.rs"]
mod tests;
