use super::*;
use khor_workbench::durable::{DelegationPhase, Handoff, MyReview, TaskActivity, TaskPhase};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn description(phase: RunPhase) -> &'static str {
    match phase {
        RunPhase::Pending => "等待执行设备领取",
        RunPhase::Working => "正在执行",
        RunPhase::NeedsReconciliation => "执行结果待核实，请在原任务确认。查询不会重复执行。",
        RunPhase::Completed => "执行完成，成果可核验",
        RunPhase::Denied => "执行被拒绝，请在原设备检查权限",
        RunPhase::Failed => "执行失败，请在原任务检查原因",
    }
}

pub(super) fn historical(info: &TaskActivity) -> bool {
    info.run.task_revision != info.revision || info.latest != info.run.id
}

pub(super) fn current(info: &TaskActivity) -> String {
    let phase = phase_label(info.phase);
    let prefix = if historical(info) {
        "当前显示历史运行。"
    } else {
        ""
    };
    format!("{prefix}任务现为第 {} 版 · {phase}", info.revision)
}

pub(super) fn phase_label(phase: TaskPhase) -> &'static str {
    match phase {
        TaskPhase::Draft => "草稿",
        TaskPhase::Ready => "待执行",
        TaskPhase::Running => "执行中",
        TaskPhase::NeedsReconciliation => "结果待核实",
        TaskPhase::ResultsAvailable => "已产生结果",
        TaskPhase::Blocked => "任务受阻，请在原任务核实",
    }
}

pub(super) fn dispatch(item: &Handoff) -> String {
    let phase = match item.phase {
        Some(DelegationPhase::Pending) => "等待执行",
        Some(DelegationPhase::Working) => "正在交付",
        Some(DelegationPhase::NeedsReconciliation) => "交付结果待核实",
        Some(DelegationPhase::Complete) => "已收到交付回执",
        Some(DelegationPhase::Denied) => "交付被拒绝",
        None => "未派发",
    };
    let review = match item.review {
        Some(MyReview::Pending) => " · 待我审批",
        Some(MyReview::Approved) => " · 我已批准",
        Some(MyReview::Declined) => " · 我已拒绝",
        Some(MyReview::Inactive) => " · 审批已失效",
        None => "",
    };
    let history = if item.current {
        ""
    } else {
        " · 原授权已不适用"
    };
    format!("{phase}{review}{history}")
}

// Labels are hints only. All operations keep the full, validated reference.
pub(super) fn short(id: &str) -> String {
    if id.len() <= 18 || !id.is_ascii() {
        return id.to_owned();
    }
    format!("{}…{}", &id[..8], &id[id.len() - 8..])
}

// GPUI needs explicit break opportunities for unbroken hashes. Keep
// graphemes intact and never copy the presentation string to the clipboard.
pub(super) fn readable(text: &str) -> String {
    let mut output = String::new();
    let mut width = 0;
    for grapheme in text.graphemes(true) {
        if grapheme.trim().is_empty() {
            width = 0;
        } else {
            if width == 12 {
                output.push('\u{200b}');
                width = 0;
            }
            width += 1;
        }
        for c in grapheme.chars() {
            match c {
                '\n' | '\t' => output.push(c),
                '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}' => {}
                _ if !c.is_control() => output.push(c),
                _ => {}
            }
        }
    }
    output
}

// Separately assemble an exact list of public identifiers from the *current*
// verified result. Never include free text, admission proofs or body bytes.
pub(super) fn identifiers(view: &Viewer, now: Instant) -> Option<Vec<(String, String)>> {
    if let Some(task) = view.task_view(now) {
        let p = &task.context.progress;
        let mut ids = vec![
            ("执行设备".into(), p.task.node.clone()),
            ("任务存储代次".into(), p.task.store.clone()),
            ("任务".into(), p.task.task.clone()),
        ];
        for s in &task.context.sessions {
            let b = &s.binding;
            ids.push((format!("第 {} 版会话", b.revision), b.session.clone()));
            ids.push((
                format!("第 {} 版会话代次", b.revision),
                b.generation.clone(),
            ));
        }
        if let Some(latest) = &p.latest_run {
            ids.push(("最近运行".into(), latest.id.clone()));
        }
        return Some(ids);
    }
    let task = view.reference(now)?;
    let run = view.progress(now)?;
    let mut ids = vec![
        ("执行设备".into(), task.node.clone()),
        ("任务存储代次".into(), task.store.clone()),
        ("任务".into(), task.task.clone()),
        ("运行".into(), run.id.clone()),
        ("操作".into(), run.operation.clone()),
        ("输入摘要".into(), run.input_version.clone()),
    ];
    for (index, item) in run.artifacts.iter().enumerate() {
        let n = index + 1;
        ids.push((format!("成果 {n}"), item.reference.artifact.clone()));
        ids.push((format!("成果 {n} 版本摘要"), item.reference.version.clone()));
    }
    if let Some(info) = view.activity(now) {
        ids.push(("最近运行".into(), info.latest.clone()));
        if let Some(exit) = info.plan.as_ref().and_then(|p| p.exit.as_ref()) {
            ids.push(("执行出口".into(), exit.clone()));
        }
        for session in &info.sessions {
            let n = session.revision;
            ids.push((format!("第 {n} 版会话"), session.session.clone()));
            ids.push((format!("第 {n} 版会话代次"), session.generation.clone()));
        }
        for (index, item) in info.handoffs.iter().enumerate() {
            let n = index + 1;
            ids.push((format!("委派 {n} 目标"), item.target.node.clone()));
            ids.push((format!("委派 {n} 资源"), item.target.resource.clone()));
            ids.push((format!("委派 {n} 代次"), item.target.generation.clone()));
            ids.push((format!("委派 {n} 操作"), item.operation.clone()));
            if let Some(publication) = &item.publication {
                ids.push((format!("委派 {n} 回执"), publication.clone()));
            }
        }
    }
    Some(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abbreviated_labels_and_wraps_cannot_change_exact_values() {
        let hash = "12345678".repeat(8);
        assert_eq!(short(&hash), "12345678…12345678");
        assert_eq!(short("short-id"), "short-id");
        let unicode = format!("{hash}{}", "👩🏽‍🚀".repeat(48));
        assert_eq!(readable(&unicode).replace('\u{200b}', ""), unicode);
        assert_eq!(readable("a\u{202e}\u{2068}\u{1b}b"), "ab");
    }
}
