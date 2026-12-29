//! Read-only projections of verified caretaker reservations.
use super::*;
use std::collections::{BTreeMap, VecDeque};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    pub offset: usize,
    pub limit: usize,
    pub search: String,
    pub issues_only: bool,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub reservation_id: String,
    pub kind: String,
    pub at: i64,
    pub account: String,
    pub role: crate::accounts::Binding,
    pub state: &'static str,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct Page {
    pub rows: Vec<Row>,
    pub total: usize,
}

struct Matches<'a> {
    query: &'a Query,
    from: Option<&'a str>,
    to: Option<&'a str>,
    search: String,
    total: usize,
    recent: VecDeque<Row>,
}
impl Matches<'_> {
    fn add(&mut self, pending: &Pending, completion: Option<&Completion>) -> Result<()> {
        let (_, plan) = pending.plan()?;
        let names = pending.witness.accounts.iter()
            .map(|account| (account.id.as_str(), account))
            .collect::<BTreeMap<_, _>>();
        let clock = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
        // Collect forward while retaining only enough matches to return this page newest-first.
        for selected in plan.history_accounts().iter().rev() {
            let (at, state, reason) = match completion {
                Some(completion) => completion.history_role(&plan, &selected.identity)?,
                None => (plan.captured_at(), "pending", ""),
            };
            if self.query.issues_only && state == "confirmed" {
                continue;
            }
            if self.from.is_some() || self.to.is_some() {
                let day = chrono::DateTime::from_timestamp(at, 0).ok_or_else(error)?
                    .with_timezone(&clock).format("%Y-%m-%d").to_string();
                if self.from.is_some_and(|from| day.as_str() < from)
                    || self.to.is_some_and(|to| day.as_str() > to)
                {
                    continue;
                }
            }
            let account = names.get(selected.id.as_str()).ok_or_else(error)?;
            let role = account.primary_role.as_ref()
                .filter(|role| role.rid == selected.rid && role.server_id == selected.server)
                .ok_or_else(error)?;
            if !self.search.is_empty()
                && ![account.account.as_str(), role.name.as_str(), role.server_id.as_str(), pending.id.as_str()]
                    .iter().any(|value| value.to_lowercase().contains(&self.search))
                && role.rid.to_string() != self.search
            {
                continue;
            }
            self.total += 1;
            if self.recent.len() == self.query.offset + self.query.limit {
                self.recent.pop_front();
            }
            self.recent.push_back(Row {
                reservation_id: pending.id.clone(),
                kind: plan.kind().into(),
                at,
                account: account.account.clone(),
                role: role.clone(),
                state,
                reason: crate::diagnostic_redaction::scrub_unbound(reason)
                    .unwrap_or_else(|_| "[redacted]".into()),
            });
        }
        Ok(())
    }
}

impl Store {
    pub(crate) fn history(&self, query: &Query) -> Result<Page> {
        if !(1..=50).contains(&query.limit) || query.offset > 10_000 || query.search.len() > 512 {
            return Err("托管历史查询范围无效".into());
        }
        let (from, to) = crate::history::dates(query.date_from.as_deref(), query.date_to.as_deref())?;
        let mut matches = Matches {
            query, from, to, search: query.search.trim().to_lowercase(),
            total: 0, recent: VecDeque::new(),
        };
        let loaded = journal::visit_history(self, &mut |item| {
            matches.add(&item.pending, Some(&item.completion))
        })?;
        if let Some(pending) = loaded.document.pending.as_ref() {
            matches.add(pending, None)?;
        }
        Ok(Page {
            rows: matches.recent.into_iter().rev().skip(query.offset).collect(),
            total: matches.total,
        })
    }
}
