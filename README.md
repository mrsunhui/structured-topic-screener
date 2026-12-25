# 结构化选题成熟度筛查

一个本地运行的 Tauri 2 桌面应用，用来把《手术护理方向专业期刊选题指南》里的选题论证过程做成可评分、可复盘、可审计的工作台。

当前是 v0.1 开发中的第一版，不是已验证量表；结果只作内部筛查参考。

## 目前做到哪里

- `core/`：纯 Rust 的 rubric、门槛、0–4 评分、百分制总分、分档、SQLite 存取、审计 hash chain、离线评审包。
- `src-tauri/`：Tauri 2 命令层（题目、版本、门槛、自评、审计、评审轮次/评审包）。
- `ui/`：Tauri WebView 页面。能新建候选题、改论证材料、过门槛、自评、看结果、看审计、创建评审轮次、导出评审包、导入评审结果并做对比。
- 开始页：每次启动先选“我是选题人”或“我是评审人”，选之前不加载候选题。选题人进入带侧栏的工作台；评审人只进入评审页面，看不到候选题、审计、备份、自评和结果，自己页面上只有打开/更换评审包、填写和“切换身份”。
- 评审人模式：打开评审包 JSON（`reviewpack_*.json`），看候选材料和锚点，独立确认门槛、17 项评分、写意见，生成 `reviewresult-1` JSON 文件交回选题人。门槛有异议时可以勾选“提前停止评分”，只提交门槛异议。
- 评审轮次：所有邀请的评审人都提交后会自动关闭（也可以由选题人提前“关闭本轮”）。
- 评审关闭后：选题人可以逐条回应（采纳/部分采纳/不采纳 + 理由，关联到评审提交、条目或问题），再记录最终决定（继续/修改后复评/暂缓/归档 + 理由）。决定和回应单独留痕，不改写原评分。
- 单题报告：详情页右上角“导出报告”，在应用数据区生成可打印 HTML（含门槛、17 项得分与证据、五维结果、评审摘要、回应、最终决定和审计状态），页内可点“查看报告”，也可以另存。
- 备份与恢复：侧栏“备份与恢复”能生成 SQLite 整库快照和 manifest（SHA-256、事件数），页面内列出内部备份并可直接恢复，也可以选外部备份文件恢复；恢复前校验完整性和审计链，先另存当前库，恢复失败会回滚。应用启动时如果当天还没有 daily 备份，会自动做一份。
- 草稿暂存：论证材料输入停顿约 0.7 秒自动暂存，也可点“暂存”；重新打开题目自动恢复并提示，新建候选题也可留一份草稿。草稿只存在 `topic_drafts` 表，不生成版本、不改题目状态、不进审计；正式保存为新版本或创建候选题后自动清除，旧版本草稿不会自动载入。
- 评审草稿：评审人填写门槛、评分和意见时同样自动暂存（约 0.7 秒，可手动“暂存”），存在应用数据区的 `reviewer-drafts/`，按 `pack_id + payload_sha256` 绑定；重新打开同一评审包自动恢复，可“清空草稿”。不写主用户数据库或审计，提交生成评审结果后自动删除。
- 界面不再显示绝对路径；文件默认留在应用数据区，需要交给别人时用“另存为…”明确选择保存位置。
- AI 辅助（可选，默认关闭）：侧栏“AI 设置”里只需要选模型（DeepSeek、通义千问、Kimi、OpenAI 预设，接口地址自动对应）和填 API Key。API Key 用 XChaCha20-Poly1305 加密后存在应用数据区的 `ai/credential.json`，随机密钥也放同目录的 `vault.key`，启动时自动解锁；这是在同机防直接看见，不是强安全保护。支持“测试连接”。目前只做 PICO 草稿：生成后先展示，点“填入 PICO”才进入表单，不参与评分，调用记录写入 `ai_runs`。
- 测试：`cargo test -p screener-core` 31 个，另有 `cargo test -p structured-topic-screener --lib` 的 4 个便携路径测试。

还没做：含附件的 ZIP 备份、附件上传、跨天后台定时备份（每日备份现在在应用启动时检查）、PICO 以外的其他 AI 任务（文献提取、完整性检查等）。

## 怎么跑

在当前工作区里，Rust 工具链和 cargo 缓存放在工作区的 `.rustup`、`.cargo-home` 下（Rust 1.101）。项目里放了个小脚本指过去：

```sh
./scripts/cargo.sh test -p screener-core
./scripts/cargo.sh check -p structured-topic-screener
./scripts/cargo.sh run -p structured-topic-screener
```

`./scripts/run-dev.sh` 会用项目下的 `dev-data/` 当数据目录，不碰你正式的数据。

数据目录默认是 Tauri 的应用数据目录；开发时可以用 `SCREENER_DATA_DIR` 覆盖。数据库是 `app.sqlite`。

### Windows / Linux 自动构建

`.github/workflows/desktop-builds.yml` 推送到 `main` 时**默认只构建 Windows**；在 Actions 页面手动 `workflow_dispatch` 时勾选 `include_linux`，才会同时构建 Linux。

- Windows runner 生成便携 exe，artifact 名为 `structured-topic-screener-windows-x64`
- Ubuntu 22.04 runner 生成 AppImage，artifact 名为 `structured-topic-screener-linux-x64`

从 GitHub Actions 页面下载 artifact，把 `结构化选题成熟度筛查-Windows.exe` 或 `结构化选题成熟度筛查-Linux.AppImage` 放到 U 盘根目录即可。CI 只负责构建，还需要在真实 Windows / Linux 电脑上打开验证一次。

### Gitee Go Linux 构建

Gitee Go 流水线在 `.workflow/流水线-202612251323.yml`。在 Gitee 仓库的「流水线」页点「运行」，或者提交信息包含 `gitee-build` 并推送到 `main` 时触发。它用 Gitee Go 的 Ubuntu 22.04 云端 runner 构建 Linux AppImage，全程约 22 分钟。

成功后产物暂存为 `LINUX_APPIMAGE`（`artifact_LINUX_APPIMAGE.tar.gz`，7 天内有效），解压后是 `结构化选题成熟度筛查-Linux.AppImage`。Gitee Go 每月有 500 分钟免费额度；这条流水线只做 Linux，Windows 便携 exe 仍需 GitHub Actions 或 Windows 主机。

Linux 版从启动起就使用原生窗口标题栏（由 `tauri.linux.conf.json` 覆盖，避免 Wayland 下动态切换 decorations 后标题栏拖动失效）；页面最顶部的 14px 也可拖动窗口。

Ubuntu 上直接双击 AppImage 时，首次启动会向 `~/.local/share/applications/structured-topic-screener.desktop` 写入桌面入口，并把 hicolor 图标装到用户目录；文件管理器里的 AppImage 还会通过 `metadata::custom-icon` 尝试设置应用图标。之后可从 Ubuntu 应用列表搜索「结构化选题成熟度筛查」启动。AppImage 文件名改了或移动到别处，再启动一次即可更新入口。

### 便携模式

在便携目录（例如 U 盘根目录）放一个 `portable.mode` 文件，并在它旁边建 `data/` 目录。程序启动时会从自身可执行文件位置向上查找 `portable.mode`，找到就使用 `<便携目录>/data/`，不再使用系统 AppData。macOS 的 `.app` 包内可执行文件也能向上找到便携目录；Linux AppImage 会优先使用 `APPIMAGE` 环境变量指向的真实 AppImage 路径。

```text
Screener/
  portable.mode
  data/
  结构化选题成熟度筛查.app
```

以后加入 Windows/Linux 时也直接放根目录，并加平台后缀，例如
`结构化选题成熟度筛查-Windows.exe`、`结构化选题成熟度筛查-Linux.AppImage`。
本地已生成未签名的 macOS 测试包 `dist/Screener-macOS-test/`，Gitee Go 已成功生成 Linux AppImage；Windows 版本还没构建。

优先级是：`SCREENER_DATA_DIR` 环境变量 → 便携 `portable.mode` 旁的 `data/` → 系统应用数据目录。

## 目录

```
core/                纯 Rust 领域/存储库
  assets/rubric_v0_1.json
  migrations/001_init.sql
  src/{rubric,scoring,audit,store,review,error}.rs
  tests/
src-tauri/           Tauri 2 壳、命令、权限、图标
ui/                  桌面窗口里的表单和页面
docs/立项文档/       需求文档、技术设计、量化方案、选题指南
docs/过程资料/       文档制作脚本和预览
samples/             演示用评审包（对应 dev-data）
scripts/             本地 cargo 启动脚本
```

## 规则入口

- 条目、0–4 锚点、门槛、权重和分档在 `core/assets/rubric_v0_1.json`。
- 评分、缺失、NA、证据校验在 `core/src/scoring.rs`。
- 入库和版本/审计在 `core/src/store.rs`。
- 离线评审包在 `core/src/review.rs`。
- Tauri 命令在 `src-tauri/src/lib.rs`。

改权重、阈值或锚点时新建 rubric 版本，不要改 `rubric_v0_1.json` 里的旧值；旧分数依赖旧版本。

## 演示数据

`dev-data/` 里有一条已经自评（75 分，B 档）、发过一轮 R1 评审的候选题；`samples/demo_reviewpack.json` 是同一轮导出的评审包。在开始页选“我是评审人”打开它，走完评分后把生成的 `reviewresult` 文件交回选题人；再从开始页选“我是选题人”，到“评审”页导入。想从空库开始，删掉 `dev-data/` 再运行 `./scripts/run-dev.sh` 即可（会重新建库，不会自动生成演示数据了）。

## 当前已知 TODO

- 暂缓/归档之后的恢复、以及选择“继续”后直接发起新一轮的快捷入口还没接。
- 每日备份目前只在应用启动时检查；后台定时、30 天保留策略还没做。备份是 SQLite 快照 + manifest JSON，不是带附件的 ZIP。
- 附件上传只在 schema 里有表，界面还没接。
- 复评和新版本的差异对比还没有专门页面。
- AI 目前只有 PICO 草稿；文献提取、完整性检查、自评后的参考意见还没接。

- 启动画面：应用冷启动时先显示 `ui/splash.jpg`（480×260 画幅）约 0.8 秒，数据加载更慢则一直显示，就绪后淡出到身份选择页。
