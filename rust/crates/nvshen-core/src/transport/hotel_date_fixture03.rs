use super::*;
use crate::free_rewards::hotel_date::rules::Plan;

#[derive(Default)]
pub(super) struct DelayedRun {
    before: u8,
    plot: Option<u32>,
    nodes: Vec<u32>,
    confirmed: usize,
}
impl DelayedRun {
    pub(super) fn start(&mut self, value: &Value, before: u8) -> Result<(), String> {
        let plot = value["plot_id"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or("Invalid delayed fixture plot")?;
        let skip = match value["skip"].as_u64() {
            Some(0) => false,
            Some(1) => true,
            _ => return Err("Invalid delayed fixture skip".into()),
        };
        let plan = Plan::parse(Some(&json!({
            "skip":skip, "tiers":[{"plot":plot,"times":1}],
        })))?;
        let tier = plan.tiers.first().ok_or("Delayed fixture tier is absent")?;
        self.before = before;
        self.plot = Some(plot);
        self.nodes = if skip { Vec::new() } else { tier.nodes.clone() };
        self.confirmed = 0;
        Ok(())
    }
    pub(super) fn node(&mut self, value: &Value) -> Result<(), String> {
        let plot = value["plot_id"].as_u64();
        let id = value["progress"].as_u64();
        if plot != self.plot.map(u64::from)
            || self.nodes.get(self.confirmed).copied().map(u64::from) != id
        {
            return Err("Delayed fixture node is not the next original best-path reward".into());
        }
        self.confirmed += 1;
        Ok(())
    }
    pub(super) fn observed(&self, actual: u8) -> u8 {
        if self.plot.is_some() && self.confirmed < self.nodes.len() {
            self.before
        } else {
            actual
        }
    }
}

pub(super) fn sql_fixture(
    fault: Fault,
    control: &Control,
) -> Result<Option<crate::receipts::hotel_date_fixture03::Registration>, String> {
    let stage = match fault {
        Fault::SqlRunReserve => "run-reserve",
        Fault::SqlReserve => "step-reserve",
        Fault::SqlPrepare => "step-prepare",
        _ => return Ok(None),
    };
    crate::receipts::hotel_date_fixture03::arm(&control.journal, &control.source, stage).map(Some)
}

#[tokio::test]
async fn fixture03_delayed_quota_derives_each_original_plot_node_count() {
    for (plot, expected) in [(104, 3), (103, 4), (102, 2)] {
        let run = run(
            json!({"tiers":[{"plot":plot,"times":1}]}),
            Fault::DelayedQuota,
            5,
        )
        .await;
        cleanup(&run);
        assert_eq!(
            run.summary.kind,
            Kind::Completed,
            "plot={plot}: {}",
            run.summary.detail
        );
        assert_eq!(run.summary.done, 1);
        assert_eq!(writes(&run, 11023), 1);
        assert_eq!(writes(&run, 11024), expected);
        assert_eq!(known_nodes(&run), expected);
    }
}

#[tokio::test]
async fn fixture03_delayed_quota_resets_original_before_quota_for_ordered_repeated_plots() {
    let run = run(
        json!({"tiers":[
            {"id":"three-a","plot":104,"times":2},
            {"id":"two","plot":102,"times":1},
            {"id":"four","plot":103,"times":2},
        ]}),
        Fault::DelayedQuota,
        5,
    )
    .await;
    cleanup(&run);
    assert_eq!(run.summary.kind, Kind::Completed, "{}", run.summary.detail);
    assert_eq!(run.summary.done, 5);
    let plots = run
        .report
        .commands
        .iter()
        .filter(|(command, _)| *command == 11023)
        .map(|(_, value)| value["plot_id"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(plots, [104, 104, 102, 103, 103]);
    assert_eq!(writes(&run, 11024), 16);
    assert_eq!(known_nodes(&run), 16);
}

#[tokio::test]
async fn fixture03_delayed_quota_skip_settles_each_zero_node_run_without_waiting_for_global_nodes()
{
    let run = run(
        json!({"skip":true,"tiers":[
            {"id":"first","plot":104,"times":2},
            {"id":"second","plot":102,"times":1},
            {"id":"third","plot":103,"times":1},
        ]}),
        Fault::DelayedQuota,
        4,
    )
    .await;
    cleanup(&run);
    assert_eq!(run.summary.kind, Kind::Completed, "{}", run.summary.detail);
    assert_eq!(run.summary.done, 4);
    assert_eq!(writes(&run, 11023), 4);
    assert_eq!(writes(&run, 11024), 0);
    assert_eq!(known_nodes(&run), 0);
}

#[test]
fn fixture03_delayed_state_refuses_wrong_or_replayed_nodes_and_does_not_reuse_initial_quota() {
    let mut delayed = DelayedRun::default();
    assert_eq!(delayed.observed(5), 5);
    delayed.start(&json!({"plot_id":104,"skip":0}), 5).unwrap();
    assert_eq!(delayed.nodes, [15, 24, 28]);
    assert_eq!(delayed.observed(4), 5);
    assert!(delayed.node(&json!({"plot_id":104,"progress":24})).is_err());
    assert!(delayed.node(&json!({"plot_id":103,"progress":15})).is_err());
    for node in [15, 24, 28] {
        delayed
            .node(&json!({"plot_id":104,"progress":node}))
            .unwrap();
    }
    assert_eq!(delayed.observed(4), 4);
    assert!(delayed.node(&json!({"plot_id":104,"progress":28})).is_err());
    delayed.start(&json!({"plot_id":102,"skip":0}), 4).unwrap();
    assert_eq!(delayed.nodes, [21, 44]);
    assert_eq!(delayed.observed(3), 4);
    for node in [21, 44] {
        delayed
            .node(&json!({"plot_id":102,"progress":node}))
            .unwrap();
    }
    assert_eq!(delayed.observed(3), 3);
    delayed.start(&json!({"plot_id":103,"skip":1}), 3).unwrap();
    assert!(delayed.nodes.is_empty());
    assert_eq!(delayed.observed(2), 2);
}
