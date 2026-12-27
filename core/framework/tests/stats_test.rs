use std::time::Duration;

use framework_core::{ContextPruning, TurnMetadata, UsageMetadata};
use framework_session::stats::{
    SessionStats, format_assistant_step, format_context_pruning, format_money,
    format_session_summary, format_tool_step, format_wall_clock,
};

fn metadata_with_usage(usage: UsageMetadata) -> TurnMetadata {
    TurnMetadata {
        usage,
        ..TurnMetadata::default()
    }
}

#[test]
fn assistant_step_formats_missing_cost_and_zero_usage() {
    let metadata = TurnMetadata::default();
    let block = format_assistant_step(1, Duration::from_millis(1234), &metadata);
    let expected =
        "[stats] assistant step=1 1.23s in=0 cached=0 uncached=0 out=0 reasoning=0 total=0\n";
    assert_eq!(block, expected);
}

#[test]
fn assistant_step_formats_all_optional_fields() {
    let metadata = TurnMetadata {
        http_status: Some(200),
        log_id: Some("log-abc".to_owned()),
        response_id: Some("resp-xyz".to_owned()),
        model: Some("test-model".to_owned()),
        finish_reason: Some("tool_calls".to_owned()),
        usage: UsageMetadata {
            prompt_tokens: 100,
            completion_tokens: 20,
            total_tokens: 120,
            cached_tokens: 40,
            cache_write_tokens: 7,
            reasoning_tokens: 5,
            cost: Some(0.0012),
        },
        rate_limit_headers: vec![("x-ratelimit-remaining".to_owned(), "3".to_owned())],
        retry_after: Some("4".to_owned()),
        retry_after_ms: None,
    };
    let block = format_assistant_step(3, Duration::from_millis(2050), &metadata);
    let expected = "[stats] assistant step=3 2.05s in=100 cached=40 uncached=60 out=20 reasoning=5 total=120 finish=tool_calls cost=$0.0012 log=log-abc req=resp-xyz\n";
    assert_eq!(block, expected);
}

#[test]
fn assistant_step_trims_money_and_falls_back_to_prompt_plus_completion() {
    let metadata = metadata_with_usage(UsageMetadata {
        prompt_tokens: 10,
        completion_tokens: 5,
        total_tokens: 0,
        cost: Some(0.005),
        ..UsageMetadata::default()
    });
    let block = format_assistant_step(2, Duration::from_millis(1000), &metadata);
    assert_eq!(
        block,
        "[stats] assistant step=2 1.00s in=10 cached=0 uncached=10 out=5 reasoning=0 total=15 cost=$0.005\n"
    );
    assert_eq!(format_money(0.0), "$0");
    assert_eq!(format_money(0.005), "$0.005");
    assert_eq!(format_money(0.0055), "$0.0055");
    assert_eq!(format_money(1.23456), "$1.2346");
}

#[test]
fn assistant_step_shows_zero_cost_only_when_present() {
    let zero_cost = metadata_with_usage(UsageMetadata {
        cost: Some(0.0),
        ..UsageMetadata::default()
    });
    assert_eq!(
        format_assistant_step(1, Duration::from_millis(500), &zero_cost),
        "[stats] assistant step=1 0.50s in=0 cached=0 uncached=0 out=0 reasoning=0 total=0 cost=$0\n"
    );
    let no_cost = TurnMetadata::default();
    assert!(!format_assistant_step(1, Duration::from_millis(500), &no_cost).contains("cost="));
}

#[test]
fn tool_step_formats_ok_and_error() {
    assert_eq!(
        format_tool_step(2, "current_time", Duration::from_millis(12), true),
        "[stats] tool step=2 current_time 0.01s ok\n"
    );
    assert_eq!(
        format_tool_step(5, "python_eval", Duration::from_millis(1040), false),
        "[stats] tool step=5 python_eval 1.04s error\n"
    );
}

#[test]
fn context_pruning_is_shown_only_when_nonzero() {
    assert_eq!(
        format_context_pruning(&ContextPruning {
            omitted_turns: 0,
            omitted_tokens: 0,
        }),
        None
    );
    assert_eq!(
        format_context_pruning(&ContextPruning {
            omitted_turns: 2,
            omitted_tokens: 0,
        }),
        Some("[stats] context pruned omitted_turns=2 omitted_tokens=0\n".to_owned())
    );
    assert_eq!(
        format_context_pruning(&ContextPruning {
            omitted_turns: 0,
            omitted_tokens: 500,
        }),
        Some("[stats] context pruned omitted_turns=0 omitted_tokens=500\n".to_owned())
    );
    assert_eq!(
        format_context_pruning(&ContextPruning {
            omitted_turns: 3,
            omitted_tokens: 1200,
        }),
        Some("[stats] context pruned omitted_turns=3 omitted_tokens=1200\n".to_owned())
    );
}

#[test]
fn wall_clock_formats_hours_minutes_seconds() {
    assert_eq!(format_wall_clock(Duration::from_secs(0)), "00:00:00");
    assert_eq!(format_wall_clock(Duration::from_secs(3723)), "01:02:03");
    assert_eq!(format_wall_clock(Duration::from_secs(90061)), "25:01:01");
}

#[test]
fn summary_formats_zero_stats_without_cost() {
    let stats = SessionStats::new();
    let summary = format_session_summary(&stats, Duration::from_secs(0));
    let expected = concat!(
        "[stats] summary wall=00:00:00 turns=0 assistant_steps=0 tool_calls=0 in=0 cached=0 uncached=0 out=0 reasoning=0 total=0\n",
        "[stats] tools none\n",
    );
    assert_eq!(summary, expected);
}

#[test]
fn summary_accumulates_tokens_tools_and_optional_cost() {
    let mut stats = SessionStats::new();
    stats.record_turn();
    stats.record_turn();
    let metadata = metadata_with_usage(UsageMetadata {
        prompt_tokens: 10,
        completion_tokens: 4,
        total_tokens: 14,
        cached_tokens: 2,
        reasoning_tokens: 1,
        cost: Some(0.0003),
        ..UsageMetadata::default()
    });
    stats.record_assistant(&metadata);
    stats.record_assistant(&metadata);
    stats.record_tool("current_time", Duration::from_millis(120), true);
    stats.record_tool("python_eval", Duration::from_millis(500), true);
    stats.record_tool("current_time", Duration::from_millis(20), false);
    let summary = format_session_summary(&stats, Duration::from_secs(3723));
    let expected = concat!(
        "[stats] summary wall=01:02:03 turns=2 assistant_steps=2 tool_calls=3 in=20 cached=4 uncached=16 out=8 reasoning=2 total=28 cost=$0.0006\n",
        "[stats] tools current_time x2 0.14s · python_eval x1 0.50s\n",
    );
    assert_eq!(summary, expected);
}

#[test]
fn summary_omits_cost_when_no_step_reported_cost() {
    let mut stats = SessionStats::new();
    stats.record_turn();
    stats.record_assistant(&metadata_with_usage(UsageMetadata {
        prompt_tokens: 3,
        completion_tokens: 2,
        ..UsageMetadata::default()
    }));
    let summary = format_session_summary(&stats, Duration::from_secs(1));
    let expected = "[stats] summary wall=00:00:01 turns=1 assistant_steps=1 tool_calls=0 in=3 cached=0 uncached=3 out=2 reasoning=0 total=5\n[stats] tools none\n";
    assert_eq!(summary, expected);
}

#[test]
fn cost_accumulates_only_from_present_values() {
    let mut stats = SessionStats::new();
    stats.record_assistant(&metadata_with_usage(UsageMetadata::default()));
    assert_eq!(stats.cost, None);
    stats.record_assistant(&metadata_with_usage(UsageMetadata {
        cost: Some(0.25),
        ..UsageMetadata::default()
    }));
    assert_eq!(stats.cost, Some(0.25));
    stats.record_assistant(&metadata_with_usage(UsageMetadata::default()));
    assert_eq!(stats.cost, Some(0.25));
    stats.record_assistant(&metadata_with_usage(UsageMetadata {
        cost: Some(0.75),
        ..UsageMetadata::default()
    }));
    assert_eq!(stats.cost, Some(1.0));
}

#[test]
fn stats_step_counter_is_monotonic_and_shared() {
    let mut stats = SessionStats::new();
    assert_eq!(stats.begin_step(), 1);
    stats.record_tool("current_time", Duration::from_millis(1), true);
    assert_eq!(stats.begin_step(), 2);
    stats.record_assistant(&TurnMetadata::default());
    assert_eq!(stats.begin_step(), 3);
    assert_eq!(stats.step_counter, 3);
    assert_eq!(stats.assistant_steps, 1);
    assert_eq!(stats.tool_calls, 1);
}
