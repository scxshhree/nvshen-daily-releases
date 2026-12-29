//! An independent entry retains the complete saved source. UI scope can only narrow it.
use crate::{activity_entries::Options, festivalclaim::ManualActivityTier, settings::festivalclaim::Original};
use serde_json::{json, Value};

#[derive(Clone)]
pub(crate) enum Scope {
    Saved,
    Preview(Option<Vec<u32>>),
    Confirmed(Vec<u32>),
    PreviewTier(ManualActivityTier),
    ConfirmedTier(ManualActivityTier, Option<u32>),
}

#[derive(Clone)]
pub(crate) struct Binding {
    original: Original,
    options: Options,
    scope: Scope,
}
impl Binding {
    pub(crate) fn capture(original: Original, key: &str, scope: Scope) -> Result<Self,String> {
        original.current()?;
        let options = Options::from_source(&Self::evidence(&original, key, &scope))?;
        Ok(Self { original, options, scope })
    }
    fn evidence(original: &Original, key: &str, scope: &Scope) -> Value {
        let mut source = original.evidence();
        source["activityEntry"] = json!(key);
        match scope {
            Scope::Saved => {}
            Scope::Preview(bids) => {
                source["activityPreview"] = json!(true);
                if let Some(bids) = bids { source["activityPreviewBids"] = json!(bids); }
            }
            Scope::Confirmed(bids) => source["activitySelection"] = json!(bids),
            Scope::PreviewTier(tier) => {
                source["activityPreview"] = json!(true);
                source["activityPreviewBids"] = json!([tier.bid]);
                source["activityManualTier"] = json!(tier);
            }
            Scope::ConfirmedTier(tier, level) => {
                source["activitySelection"] = json!([tier.bid]);
                source["activityManualTier"] = json!(tier);
                if let Some(level) = level { source["activityManualLevel"] = json!(level); }
            }
        }
        source
    }
    pub(crate) fn current(&self) -> Result<(),String> { self.original.current() }
    pub(crate) fn original_is(&self, original: &Original) -> bool { self.original.same(original) }
    pub(crate) fn options(&self) -> &Options { &self.options }
    pub(crate) fn clear_dry_for_full_approval(&mut self) { self.options.dry = false; }
    pub(crate) fn source(&self) -> Result<Value,String> {
        self.current()?;
        Ok(Self::evidence(&self.original, &self.options.key, &self.scope))
    }
}
