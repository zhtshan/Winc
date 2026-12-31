//! 终端的运行状态，显示在终端标签和项目列表中。
//!
//! Claude Code 空闲时进程仍在运行，要靠它自己的报告与工作中区分：终端支持程序状态协议时它以
//! OSC 7501 报告状态，标题不再带记号；否则只能看标题。

use winc_pty::protocol::StatusState;

use super::TermTab;

/// Claude Code 在状态报告中使用的程序名。
const CLAUDE_APP: &str = "claude-code";

/// Claude Code 不报告状态时，空闲时加在终端标题前的记号。
const CLAUDE_IDLE_MARK: char = '✳';

/// 终端的运行状态，按要紧的程度从低到高。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TermActivity {
    /// 没有程序在运行。
    Idle,
    /// Claude Code 在运行，正等待输入。
    Claude,
    /// 有程序在运行。
    Running,
}

impl TermTab {
    /// 标签的运行状态：拆分时取各个终端里最要紧的一个。
    pub fn group_activity(&self) -> TermActivity {
        let activity = self.panes().map(Self::activity).max();
        activity.unwrap_or(TermActivity::Idle)
    }

    /// 这一个终端的运行状态。
    pub fn activity(&self) -> TermActivity {
        if self.busy().is_none() {
            return TermActivity::Idle;
        }
        let claude_waits = match &self.status {
            Some(status) if status.state == StatusState::Working => false,
            Some(status) if status.app.as_deref() == Some(CLAUDE_APP) => true,
            _ => self.title.starts_with(CLAUDE_IDLE_MARK),
        };
        match claude_waits {
            true => TermActivity::Claude,
            false => TermActivity::Running,
        }
    }
}

#[cfg(test)]
mod tests {
    use winc_pty::protocol::{ProgramStatus, Size};

    use super::*;

    #[test]
    fn an_idle_claude_is_not_reported_as_running() {
        let size = Size {
            cols: 20,
            rows: 1,
            width: 0,
            height: 0,
        };
        let mut tab = TermTab::new(1, size);
        tab.process = "claude".into();
        tab.title = "✳ Claude Code".into();
        assert_eq!(tab.activity(), TermActivity::Claude);
        tab.title = "◐ Claude Code".into();
        assert_eq!(tab.activity(), TermActivity::Running);
        // 报告状态时标题不带记号。
        tab.title = "Claude Code".into();
        let mut status = ProgramStatus {
            state: StatusState::Idle,
            kind: None,
            progress: None,
            app: Some("claude-code".into()),
            title: None,
            msg: None,
        };
        tab.status = Some(status.clone());
        assert_eq!(tab.activity(), TermActivity::Claude);
        status.state = StatusState::Working;
        tab.status = Some(status);
        assert_eq!(tab.activity(), TermActivity::Running);
        // 退出 claude 回到 shell 后，残留的标题不再算数。
        tab.process = "zsh".into();
        tab.title = "✳ Claude Code".into();
        assert_eq!(tab.activity(), TermActivity::Idle);
    }
}
