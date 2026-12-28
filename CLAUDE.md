# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Winc 是用 Rust（edition 2024）编写的桌面代码编辑器，支持 macOS、Linux 和 Windows。窗口由 `winit`
提供；渲染在 CPU 上进行，使用项目自研、以外部 crate 发布的 `cpui-render`。

## 命令

```bash
cargo run -- --new-instance            # 开发构建；不会把目标交给已在运行的 Winc
cargo run --release -- <路径>           # 打开文件或文件夹
cargo build -p winc-pty                # 使用终端前需构建一次：`cargo run` 只构建 `winc`

cargo xtask test                       # 检查分层和文件行数，再测试相对 HEAD 有改动的 crate
                                       # 及依赖它们的 crate（仅 macOS 和 Linux）
cargo xtask test --base custom -- <测试名> # 与指定提交比较；-- 之后的参数传给测试程序
cargo test -p winc-core <测试名>        # 运行某个 crate 中的单个测试
```

CI 要求通过的检查，均不允许有警告：

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask test --all                 # Windows 上用 cargo test --workspace --locked --no-fail-fast
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

其他：

- `cargo xtask bench`：测量启动、内存和滚动，并对照预算。改动可能影响其中任何一项时运行。
- `cargo xtask syntax`：修改 `crates/winc-syntax/languages/*.syntax` 后重新生成
  `winc-syntax/src/lang/generated.rs`；`--check` 只检查，`--bless` 同时重写高亮快照。格式见
  `crates/winc-syntax/languages/README.md`。
- `cargo xtask vim-fixtures`：用真实的 vim 9.1 重新录制 Vim 对照用例。
- `cargo xtask server [目标…]`：把远端服务进程构建到 `target/remote-server/`；运行 Winc 时设置
  `WINC_SERVER_DIR=target/remote-server` 即可使用。

其余子命令（打包、图标、appcast）见 `xtask/src/main.rs` 开头的说明。

## 架构

每个 crate 和大多数模块的开头都有 `//!` 注释，说明职责和不变量，先读它。各 crate 的职责表见 README。

**分层。** workspace 内部的依赖只能指向更底层的 crate，允许的依赖列在 `xtask/src/dev.rs` 的 `LAYERS`
中；新增内部依赖必须在此登记，否则 `cargo xtask test` 失败。

- `winc-core`（rope 文本、选区、事务、撤销、差分）→ `winc-editor`（`Editor`、`Document`、
  `Workspace`、Git、格式化；无界面）→ `winc-app`（窗口、输入、绘制）。`winc` 只是程序入口。
- 只有 `winc-app` 同时依赖编辑器和渲染层。编辑行为放在 `winc-core` 或 `winc-editor`，不放在应用层。
- `winc-vim` 在 `Host` 提供的文本上工作，不知道编辑器和窗口的存在。
- `winc-preview` 负责解析和光栅化，`winc-typeset` 负责 Markdown 排版，应用层负责绘制。

**位置。** 文本内核和编辑器中的位置都是 `char` 偏移，行号、列号从 0 起。只有 LF、CRLF、CR 算换行。

**`winc-app` 的事件流。** `winc.rs` 实现 winit 的 `ApplicationHandler`，管理全部窗口，每个窗口一个
`App`。窗口事件按 `WindowId` 分发，后台任务的消息（经 `WindowProxy` 发出）按 `WindowKey` 分发，
跨窗口的事情也在这一层处理。`app/input/` 把键盘和鼠标事件转成 `winc_keymap::Action`，或直接修改状态。
`app/` 的子模块按功能为 `App` 添加方法，自身不持有长期状态。`view/` 根据这些状态绘制一帧。

**几何**统一在 `winc-layout` 中计算，单位是逻辑像素，绘制和点击判定共用同一份。需要调整时改这里，不要在
`view/` 和 `app/input/` 中各算一遍。

**远端文件。** 远端文件用虚拟路径表示，与本机路径共用 `Path` 类型，因此任何路径都可能在 SSH 主机上。
`winc-backend` 负责解析虚拟路径，并通过子进程（通常是 `ssh`）的标准输入输出与主机上的 `winc-server`
通信。

- `winc-app`、`winc-editor`、`winc-preview` 必须使用 `winc_backend::fs`，不能直接使用 `std::fs` 或
  `Path::exists` 等方法，由各自的 `clippy.toml` 强制检查。只访问本机文件的模块用带 `reason` 的
  `allow` 标注。
- 远端请求是同步的，绝不能在界面线程上执行（`winc_backend::remote::forbid_blocking`）。使用
  `winc_editor::background`；会阻塞在子进程上的工作用其中的 `spawn_blocking`。

**终端。** shell 运行在独立的辅助进程 `winc-pty` 中，程序在主程序所在目录查找它，也可用环境变量
`WINC_PTY` 指定。两端共用 `winc-pty/src/protocol.rs` 中的分帧协议。

## 约定

- `.rs` 文件超过 1500 行时 `cargo xtask test` 会失败，应按职责拆分。部分文件已接近上限。
- clippy 只读取最近的一份 `clippy.toml`，修改根目录的那份时，要同步修改
  `crates/{winc-app,winc-editor,winc-preview}/clippy.toml`。
- 默认禁止 `unsafe_code`，公开条目必须有文档（见 `[workspace.lints]`）。
- 注释和文档注释用简体中文，语气正式、中性，每行不超过 100 列。说明代码做什么、为什么这样做，不写
  修改经过。
- 界面文案通过 `winc-i18n` 的 `t!("id")` 引用。新增文案时，在 `locales/en-US` 和 `locales/zh-CN` 的
  同名 `.ftl` 文件中各加一条。
- 避免引入新依赖：二进制体积和启动时间都有严格要求。
- 测试针对行为，不针对外观（颜色、动画、布局细节）。每项功能最多一两个有针对性的测试，没有也可以。
  优先覆盖数据丢失、写错目标和状态损坏。删除或削弱仍然适用的测试前先询问。
- `winc-app/src/app/snapshot/` 中的界面测试驱动一个离屏渲染的 `App`。设置 `WINC_SNAPSHOT_DIR` 可保存
  截图；只用于截图的测试标了 `#[ignore]`，用 `cargo test -p winc-app <测试名> -- --ignored` 运行。

## 分支与 Git

本仓库是 `DEEIX-AI/Winc` 的 fork。

| 分支 | 用途 | 规则 |
|---|---|---|
| `dev` | 跟随上游 `dev` | 只比上游多 fork 的 CI 提交，不在此开发 |
| `custom` | 长期定制分支，也是发版分支 | 功能合并到这里 |
| `feat/*` | 单个功能 | 从 `custom` 建分支，完成后合回 `custom` |

- 上游发布新版本后，把它的发布 tag（如 `v0.4.0`）合并到 `custom`，不要合并上游 `dev` 上未发布的
  提交。
- 同步 `dev`（会改写历史，需要强制推送）：

  ```bash
  git fetch git@github.com:DEEIX-AI/Winc.git dev
  git rebase FETCH_HEAD dev
  git push --force-with-lease origin dev
  ```

- 提交标题和 PR 标题的格式为 `type: subject`：`type` 用英文，`subject` 和提交正文用中文，不写括号
  scope。`type` 可选 `build`、`chore`、`ci`、`docs`、`feat`、`fix`、`perf`、`refactor`、`revert`、
  `style`、`test`。CI 检查每个提交。
- PR 提交到 `custom`，按 `.github/pull_request_template.md` 填写，有可见变化时附上改动前后的截图。

## 发版

在 `custom` 上从 tag 发版，不使用 `main`。版本号是 `VERSION` 文件中的那一行，各 crate 不带版本号。

1. 修改 `VERSION`。版本号不带后缀（如 `0.4.101`）：带 `-` 的版本按预发布处理，不从本仓库检查更新。
2. 写 `release/notes/<版本号>.md`：中文在前，英文放在 `<details>` 内。缺少该文件时构建失败。
3. 提交到 `custom`，打附注 tag `v<版本号>`，推送分支和 tag。
4. 手动触发构建（fork 中推送 tag 不会自动构建）：

   ```bash
   gh workflow run release.yml -R zhtshan/Winc --ref refs/tags/v<版本号>
   ```

5. 构建生成草稿 Release，在 GitHub 页面发布后，已安装的应用才能检查到更新。

更新地址由 `release/common/config.mjs` 的 `channelBase` 决定。流程细节见 `release/README.md`，其中
关于合并到 `main` 触发发布的部分是上游的流程。
