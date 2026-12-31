//! 项目列表中各项目签出的分支，以及同一仓库的项目排在一起。
//!
//! 项目可以是仓库的子目录：各工作树中相同位置的子目录排在一起，同一仓库的不同子目录互不相干。
//!
//! 只读取本机目录中 `.git` 下的文件；远端项目读取会阻塞界面线程，不归组也不显示分支。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use winc_editor::git::{Checkout, checkout, find_root};

use super::{Slot, Winc, WindowKey};

/// 分支信息的有效时间：终端中切换分支后，过了这段时间的下一个事件重新读取。
const FRESH: Duration = Duration::from_secs(2);

/// 排在一起的依据：仓库共用的 `git` 目录，和项目目录在工作树中的位置。
type Place<'a> = (&'a Path, &'a Path);

/// 一个目录上次读到的内容。
struct Entry {
    at: Instant,
    checkout: Option<Checkout>,
    /// 目录相对工作树根目录的位置，就是根目录时为空。
    inside: PathBuf,
}

/// 按项目目录缓存的签出信息。
#[derive(Default)]
pub(super) struct Checkouts(HashMap<PathBuf, Entry>);

impl Checkouts {
    pub(super) fn get(&self, root: &Path) -> Option<BranchOf<'_>> {
        self.0.get(root)?.checkout.as_ref().map(BranchOf)
    }

    /// 目录所在仓库的共用 `git` 目录，和目录在工作树中的位置：两者都相同的项目排在一起。
    pub(super) fn repo_of(&self, root: &Path) -> Option<Place<'_>> {
        let entry = self.0.get(root)?;
        Some((entry.checkout.as_ref()?.repo.as_path(), &entry.inside))
    }

    fn main(&self, root: &Path) -> bool {
        let found = self.0.get(root).and_then(|e| e.checkout.as_ref());
        found.is_some_and(|c| c.main)
    }
}

/// 借用的签出信息。
#[derive(Clone, Copy)]
pub(super) struct BranchOf<'a>(&'a Checkout);

impl<'a> BranchOf<'a> {
    pub(super) fn branch(self) -> Option<&'a str> {
        self.0.branch.as_deref()
    }
}

impl Winc {
    /// 读取新出现的和过期的项目目录。
    pub(super) fn refresh_checkouts(&mut self) {
        let now = Instant::now();
        for slot in &self.windows {
            let Some(root) = slot.root().filter(|root| !winc_backend::is_remote(root)) else {
                continue;
            };
            let fresh = self.checkouts.0.get(root);
            if fresh.is_some_and(|entry| now.duration_since(entry.at) < FRESH) {
                continue;
            }
            let top = find_root(root);
            let inside = top.as_ref().and_then(|top| root.strip_prefix(top).ok());
            let entry = Entry {
                at: now,
                checkout: top.as_deref().and_then(checkout),
                inside: inside.map(Path::to_path_buf).unwrap_or_default(),
            };
            self.checkouts.0.insert(root.to_path_buf(), entry);
        }
    }

    fn repo_of(&self, slot: &Slot) -> Option<Place<'_>> {
        self.checkouts.repo_of(slot.root()?)
    }

    /// 组 `group` 中的项目按仓库分成的各段：段按其中最靠前的项目排列，段内主工作树在前。
    pub(super) fn repo_blocks(&self, group: WindowKey) -> Vec<Vec<WindowKey>> {
        let mut blocks: Vec<(Option<Place<'_>>, Vec<&Slot>)> = Vec::new();
        for slot in self.windows.iter().filter(|slot| slot.group == group) {
            let repo = self.repo_of(slot);
            let same = blocks
                .iter_mut()
                .find(|(r, _)| repo.is_some() && *r == repo);
            match same {
                Some((_, block)) => block.push(slot),
                None => blocks.push((repo, vec![slot])),
            }
        }
        (blocks.into_iter())
            .map(|(_, mut block)| {
                block.sort_by_key(|slot| !slot.root().is_some_and(|r| self.checkouts.main(r)));
                block.into_iter().map(|slot| slot.key).collect()
            })
            .collect()
    }

    /// 是否有项目没有和同一仓库的项目排在一起。每个事件之后都检查，不分配内存。
    fn worktrees_scattered(&self) -> bool {
        self.windows.iter().enumerate().any(|(at, slot)| {
            let Some(repo) = self.repo_of(slot) else {
                return false;
            };
            let mut earlier = (self.windows[..at].iter().rev()).filter(|s| s.group == slot.group);
            let Some(previous) = earlier.next() else {
                return false;
            };
            let same = |s: &Slot| self.repo_of(s) == Some(repo);
            if same(previous) {
                let main = |s: &Slot| s.root().is_some_and(|r| self.checkouts.main(r));
                main(slot) && !main(previous)
            } else {
                earlier.any(same)
            }
        })
    }

    /// 把同一仓库的项目排到一起。
    pub(super) fn group_worktrees(&mut self) {
        while self.worktrees_scattered() {
            let found = (self.windows.iter().map(|slot| slot.group)).find_map(|group| {
                let keys = self.repo_blocks(group).concat();
                let now = (self.windows.iter()).filter(|s| s.group == group);
                (!now.map(|s| s.key).eq(keys.iter().copied())).then_some((group, keys))
            });
            let Some((group, keys)) = found else {
                break;
            };
            self.arrange(group, &keys);
        }
    }
}
