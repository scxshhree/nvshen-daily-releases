//! Display identifiers and saved criteria only; no protocol or path inputs.
pub use super::domain::Input;
use serde::Serialize;
use serde_json::Value;
#[derive(Clone,Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Partner{pub partner_id:u32,pub star:u8,pub power:u64}
#[derive(Clone,Debug,Serialize)]
pub struct SavedOptions{pub revision:Option<String>,pub options:Input}
#[derive(Debug,Serialize)]
pub struct Catalog{pub partners:Vec<Partner>,pub rules:Value,pub saved:SavedOptions}
#[derive(Debug,Serialize)]
pub struct EquipmentCatalog{pub partner:u32,pub items:Vec<Value>}
#[derive(Clone,Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct ResultSummary{pub detail:String,pub rolls:u16,pub saves:u16,pub spent:u32,pub item:Value,pub receipts:Vec<String>,pub stopped:bool,pub pending:bool,pub success:bool,pub history_id:Option<String>,pub history_error:Option<String>}
