# 源仓库同步与分支增量对照（2026-11-11）

## 本次实际结果

- 本地 `main` 和当前仓库的 `origin/main` 均从 `40e3e550` 快进到源仓库的 `729ecba3`，共补入 649 个提交，没有生成合并提交。
- 同步后的完整提交为 `729ecba368ba28f195385bfc1ad996aacd2486dc`，提交时间为 2026-11-10 16:40:31 +08:00。
- `origin/main` 禁止直接推送：GitHub 返回 `GH006: Cannot change this locked branch`。只读检查确认保护配置同时开启了 `allow_fork_syncing`，随后使用 GitHub 原生 `merge-upstream` 接口完成 fast-forward；没有修改分支保护。
- 同步后重新 fetch 并查询远端引用，确认本地 `main`、`origin/main`、`upstream/main` 三者一致。
- 当前检出分支仍为 `glory_dev`，本地及远端均为 `e1178fb87e06651a3e7b23b834ad31605689ccba`；没有向它合并、变基或回移本轮上游代码。
- 原有未提交内容保持原样：`.gitignore` 新增 `/dist`，以及未跟踪的 `tools/macos/README.md`、`tools/macos/uninstall-test-input-methods.command`。本报告另行新增，未提交。

## “上次同步”的两个基线

这里必须区分 **main 的历史同步** 与 **开发分支的选择性整合**。

| 比较内容 | 基线 | 本次位置 | 增量 |
| --- | --- | --- | --- |
| 本地及当前仓库的 main | `40e3e550`，2026-09-27 克隆时的位置 | `729ecba3` | 649 个提交 |
| 上次已核对、选择性整合的源代码 | `0f17aa15`，见 2026-10-23 整合记录 | `729ecba3` | 281 个提交，1,380 个文件，新增 112,629 行、删除 2,137,697 行 |
| glory_dev 上次整合之后 | `92ff0d76`，2026-10-23 的整合提交 | `e1178fb8` | 2 个提交，28 个文件，新增 207 行、删除 55 行 |

上次整合文档是 [upstream-integration-2026-10-23.md](upstream-integration-2026-10-23.md)；
更早的 [upstream-comparison-2026-10-23.md](upstream-comparison-2026-10-23.md) 对照到 `10e86493`，晚些时候的实际整合记录已推进到 `0f17aa15`，本次使用后者作为增量基线。

`92ff0d76` 是选择性适配提交，没有把上游历史作为父提交合入。因此当前两条分支的 Git 共同祖先仍是 `40e3e550`；
`main...glory_dev` 的提交数量为 **649 / 25**。这不表示上次回移的修复没有生效，也不能把 main 的全部 649 个提交都称为“上次整合后的新改动”。

上游的大量删除包含词库、释义表等数据源迁往独立仓库；不能按删行数量理解成对应产品能力被移除。

## glory_dev 自上次整合后的两个提交

| 提交 | 改动与检查结果 |
| --- | --- |
| `c5c272fc`，2026-10-23，`feat(platform): 默认开启 Shift 大写字母候选组句` | 将配置枚举及配置模板的默认值改成 `compose`，同步桌面平台说明及相关测试。Core 自身初始仍关闭，由平台应用配置；显式配置 `passthrough` 仍受尊重。最新 main 默认仍为 `passthrough`，所以默认行为差异依然存在。 |
| `e1178fb8`，2026-10-24，`fix(core): 保留 Shift 大写输入的预览大小写` | 补全英文兜底、表达式、问字、原样候选、光标后余串的原始大小写显示；拼音分段还原时跳过显式单引号。新增 6 个预编辑回归测试，覆盖 `UUID`、`IMPORT`、`V1+2`、`Ab-9`、`Kai'Fa` / 连续单引号以及双拼余串。最新 main 有普通拼音的 `typed_case` 与单独的 `raw_preedit`，但查询模式及余串处理仍不同，不能认定已完整覆盖此修复。 |

证据位置：

- `glory_dev:crates/qingjian-platform/src/config/shift_letter.rs`、`config/mod.rs`。
- `glory_dev:crates/qingjian-core/src/engine/query/{mod,modes,result}.rs`、`setup.rs`、`tests/preedit.rs`。
- `main:crates/qingjian-platform/src/config/shift_letter.rs:8`，默认仍为 `Passthrough`。
- `main:crates/qingjian-core/src/engine/query/modes.rs:26`、`:68`，表达式与直输路径仍使用匹配用的文本。
- `main:crates/qingjian-core/src/engine/query/result.rs:69`，大小写分段还原没有我们的跳过显式分隔符处理。
- `main:crates/qingjian-core/src/engine/query/mod.rs:135`，余串仍从 `composition.rest()` 生成。

本轮未发现这两个增量提交中可以明确认定的新缺陷；这不是对全部旧代码或各平台实机行为的无缺陷保证。

## main 自 10 月 23 日后的主要增量

以下按提交历史与重点源码归类，不是逐条审查全部 281 个提交。

| 主题 | 新增或变化 | 代表提交 |
| --- | --- | --- |
| macOS 中英切换 | 新增可选单击 Shift，加入 150 ms 冷却与 300 ms 按住上限；后来扩展双击 Shift 切第三输入法。macOS 默认不勾单击 Shift，未勾时仍按 Caps Lock 决定英文模式；关闭内置英文后固定中文。 | `590e9a6a`、`2953ad59`、`d7e92149` |
| 候选排序与逐字输入 | 按句子、词、单字分组，首音节单字前普通词名额为 6；增加第一页单字保护，修复简拼、拆读与模糊音排序，支持只列单字的模式。 | `eea4d269`、`a1f1cdb8`、`b105b11b`、`ad51a4e0`、`af9d3def`、`9c1e8563` |
| 整句与学习 | 知意模型参与词图和重排；逐字、分段选完可造词并记住整句，简拼复用；陌生词选择学习、五笔连续上屏自动组词。 | `0b10196f`、`7759ee98`、`e52eb3f4`、`8b15c02d`、`fe883bb7`、`a5fcd240`、`ba844dcd` |
| 模型策略与性能 | 去掉含章·知微，通变转为实验功能按需下载，本地整句模型默认关闭；CPU 权重量化、专用推理线程池，以及英文词表、emoji、主题图像、生词本等内存优化。 | `a5b1fd4f`、`46a45f73`、`23c91332`、`decfd2db`、`6d408552`、`35215d79`、`606b3375`、`211b435b` |
| macOS 兼容与安装 | 光标不可用时沿用当前组句锚点；拼音只在候选窗显示时给应用零宽占位；安装补系统第三方输入源表，安装后拉起新版，并停止旧剪贴板进程。 | `a95531fa`、`79df4ba6`、`96a021ed`、`b8402609`、`cfd33920` |
| 翻译与快捷键 | 英文候选可限制数量与最高位次；新增可选的无修饰回车上屏译词、Emacs 候选导航；候选译文可编辑或重新生成，符号面板增加翻译组。 | `9c0d4474`、`b079e02e`、`37913967`、`91d1a016`、`61ca4b41` |
| 输入能力 | 双拼与全拼混用、问字按部件读音及笔顺找字、UUID / 时间戳 / 日期计算、短语时间变量、英文 IPA 音标、屏蔽词、搜狗细胞词库及 BOM 文件导入。 | `8fd2de3e`、`8dd9cb98`、`23e2b4cf`、`afd518e8`、`9931d9e7`、`8a26220b`、`a6916d80`、`fd5e9f99`、`0c76bec8`、`506fd0e1`、`134eefe5` |
| 数据与升级 | 用户数据按用途分目录并迁移旧文件；词库、释义、五笔、笔画、音标和模型逐步改从独立词库 / 模型仓库取，设置支持下载排队及旧随包词库补下载。 | `0a3c60d3`、`1d279e10`、`492ee2c8`、`bea19942`、`43430d70`、`176cc06b`、`5e48eb19`、`3d730c08`、`1e1451b0` |
| 其他平台与产品 | 新增越南语 Telex 第三输入法；独立剪贴板及局域网同步；Android 界面与九宫格、游戏键盘、通讯录候选等更新；Linux AppImage / deb / rpm 交付；Windows UI-less 游戏候选、TSF 生命周期修复。 | `e1f3ba47`、`d764441e`、`541d3b71`、`0ba1f529`、`a121541e`、`d26e404a`、`0008eb4f`、`3d5fd2df`、`53f8ad81`、`9b457c0b` |

当前 main 的 macOS / Windows Server 包版本为 `0.3.4-dev`，glory_dev 的 macOS 包仍为 `0.1.8-dev`。
main 的开发代码和已发版的 `v0.3.3` 也不能混为一谈。

## 对我们已有改动的覆盖情况

| 自有行为 | 最新 main 的实际情况 | 后续取舍 |
| --- | --- | --- |
| Shift 切中英与防误切 | 已有基本功能及冷却 / 长按限制；我们的状态机还处理重复 FlagsChanged、左右键状态、延迟到达的组合键。main 单击上限为 300 ms，我们为 500 ms。 | 从“上游没有”更新为“部分覆盖”；需要迁移边界测试，不能直接替换。 |
| 英文模式所有 KeyDown 原样交给应用 | main 仍有英文候选白名单；即使不出候选，也可能处理大小写、自动空格并主动 `insert_text`，事件前段还有公共 UI 与快捷键路由。 | 仍不等价，保留我们的最前层直通要求。 |
| 默认 Shift 大写字母进组句 | main 提供 Compose 配置，但默认 Passthrough。 | 保留 `c5c272fc` 的默认策略，同时尊重用户显式配置。 |
| 大写预览、原样上屏与分隔符一致 | main 普通拼音支持大小写，但表达式 / 原样 / 兜底 / 余串及连续分隔符路径仍不同。 | 保留 `e1178fb8` 的修复意图与 6 个测试；按新 Query 接口适配。 |
| 词语只占前两页，方便逐字选 | main 现在限制首批普通词名额并保护单字，但后面仍可出现更多词，有用户已选词等例外；不是按页大小截断词语。 | 目标重叠、规则不同；先比较体验和语料再决定是否保留两页限制。 |
| 英文补全不能抢中文首位 | main 新增 `english_min_position`，可以配置让位；默认 1 不限制，`english_first` 仍未要求命中完整英文词。 | 默认规则仍未等效覆盖；可评估用新配置承载本地偏好，保留 PR #4 用例。 |
| 分段选词取消不学习、按输入上下文隔离 | main 仍先 `commit_with` 再 `hold_or_release`；held 的撤回主要标记最近学习待撤回。`EngineSession` / `swap_session` 仍没有 held 字段。 | 保留事务与会话隔离回归，尤其在上游新增整句学习后核对取消、切框及撤销。上述是源码差异，本轮未做 main 实机复现。 |
| Option+Enter 上屏高亮译词 | main 新开关是无修饰 Return / 小键盘 Enter，默认关闭，`should_commit` 要求修饰键为空。 | 有相似能力，但不能替代我们的 Option+Enter。 |
| 应用隐藏后恢复候选窗 | main 有活动 Space 重建与锚点修复，候选窗显示路径仍无 `isHidden` + `unhideWithoutActivation`。 | 我们的隐藏恢复仍需保留；不能将 Space / 光标修复当成同一问题。 |
| 安装后拉起新版、测试版隔离 | main 已补安装后启动及第三方输入源表；仍无我们的测试身份，脚本也不是相同的等待退出 / 后台启动流程。 | 启动能力部分覆盖；测试版 Bundle ID、数据隔离及进程交接仍需核对。 |
| 完整词保护、联合切分与未登录组合 | 上游词图、知意、纠错和候选分组已明显演进，但与我们的动态预算、完整词优先和显式选择撤销不是同一套实现。 | 用相同词库、模型配置与干净 / 既有学习数据做语料和延迟比较，再决定代码去留。 |

重点源码证据（均按本报告的固定提交读取）：

- `main:apps/macos/src/host/mode/switch.rs:17`、`:186`、`:254`；`main:crates/qingjian-platform/src/config/switch_key.rs:71`。
- `main:apps/macos/src/imk/controller/text.rs:63`、`:74`；`glory_dev:apps/macos/src/imk/controller/mod.rs` 的 `dispatch_event`。
- `main:crates/qingjian-core/src/ranking/mod.rs:43`、`:47`；`ranking/first_page.rs:12`。
- `main:crates/qingjian-core/src/engine/extras.rs:185`、`:222`。
- `main:crates/qingjian-core/src/engine/commit/mod.rs:94`；`held/mod.rs:14`、`:41`；`session.rs:12`、`:65`；`composing.rs:255`。
- `main:apps/macos/src/imk/controller/enter_translation.rs` 的 `should_commit`。
- `main:apps/macos/src/candidates/window.rs:134`；`glory_dev:apps/macos/src/candidates/window.rs:104`。
- `main:apps/macos/pkg/scripts/postinstall:27`；`main:apps/macos/scripts/bundle.sh`。

## 整合成本与建议

使用 `git merge-tree --write-tree --name-only --no-messages main glory_dev` 进行合并预演，退出码 1，报告 **92 个冲突路径**。
预演只生成 Git 对象，没有改动工作树、索引或分支，也没有实际执行合并。

| 冲突范围 | 路径数 |
| --- | --- |
| macOS | 26 |
| Core | 22 |
| platform | 8 |
| Windows | 7 |
| 其余 crate、CLI、Linux、根配置及文档 | 29 |

因此不建议直接在 glory_dev 上一次性解决全量 merge 冲突。更稳妥的下一轮是：

1. 从已同步 main 建迁移分支，先接 macOS 英文直通、Shift 边界和隐藏恢复。
2. 迁移上次整合后两个提交的意图与测试；适配 Query 新接口、`typed_case`、窗口读音显示和原样预编辑。
3. 补齐分段选词事务、会话隔离和 Option+Enter，再对照新候选分组决定两页限制的去留。
4. 单独评测完整词 / 联合切分 / 造词学习，最后处理配置、数据目录、外部数据源和独立测试包。

以上仅是后续建议，本次只完成 main 同步与比较。

## 验证边界

- 初次推送前，仓库 `pre-push` 钩子在当前 glory_dev 工作区自动执行 `cargo test --workspace --locked`，全流程通过；之后直接推送被远端锁定分支拒绝。
- glory_dev 的上述两个增量提交通过 `git diff --check 92ff0d76 glory_dev`。
- main 完成原生 fork 同步后，重新 fetch 并通过 `git ls-remote` 确认远端 main 为预期 SHA，glory_dev 仍为原 SHA。
- 本次未构建、安装或运行新版 main；没有进行 macOS、Windows、Linux、Android 实机验收。glory_dev 的测试结果不能作为 main 的测试结论。
- 功能覆盖判断来自重点源码和提交历史，未宣称完整审查了全部 281 个上游提交。
