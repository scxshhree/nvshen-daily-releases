//! Four-row star-god equipment: typed plan, durable execution and explicit restore.
pub(crate) mod access;
pub(crate) mod admission;
pub(crate) mod domain;
pub(crate) mod native;
pub(crate) mod receipts;
pub(crate) mod runtime;
pub mod public;
#[cfg(test)]
mod tests;

pub(crate) type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    #[error("星神穿戴配置或协议无效")]
    Rules,
    #[error("星神穿戴原角色、账号、连接或源文件已变化")]
    Custody,
    #[error("星神穿戴组合无效或槽位不足")]
    Selection,
    #[error("目标有链接或扩展星神，未改动")]
    ProtectedSlots,
    #[error("穿戴人数额度不足，未拆链接或扩展星神")]
    Capacity,
    #[error("缺少三种可用的非辅助准备星神")]
    Fillers,
    #[error("穿戴快照已变化，请重新预览")]
    Stale,
    #[error("星神穿戴记录损坏，未覆盖")]
    Receipt,
    #[error("此角色已有另一项星神穿戴操作")]
    Busy,
    #[error("存在未完成穿戴记录，请先恢复原方案")]
    Pending,
    #[error("当前有战斗进行中，未修改穿戴")]
    Combat,
    #[error("星神穿戴回包未确认；原记录保留，未重发")]
    Unconfirmed,
    #[error("穿戴后的完整列表或独立详情不一致，已停止")]
    Mismatch,
    #[error("穿戴已由其他操作修改，未覆盖新方案")]
    ManualDrift,
    #[error("星神穿戴已停止；未重发未确认操作")]
    Cancelled,
    #[error("云端密码不可用或不匹配")]
    Access,
    #[error("星神穿戴记录目录不可用")]
    Storage,
}
