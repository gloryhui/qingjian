# 保留定制行为的上游修复回移（2026-11-11）

本轮在 `glory_dev:e1178fb87e06651a3e7b23b834ad31605689ccba` 上适配首批七项更新。
来源固定为已同步的 `main:729ecba368ba28f195385bfc1ad996aacd2486dc`，
没有整体合并 main，也没有切换输入法或安装测试包。
选择范围见 [回移评估](upstream-backport-assessment-2026-11-11.md)，分支背景见 [同步与增量对照](upstream-comparison-2026-11-11.md)。

## 来源与范围

| 上游提交 | 本轮适配 |
| --- | --- |
| `950bbd19` | 模糊音末音节命中时完整消耗按键，覆盖小鹤 `cuqk` → 出勤。 |
| `41b52521` | 简拼可将 `ch` 解释为两个声母；对齐失败状态缓存，限制重复回溯。 |
| `134eefe5` | 现有 TSV 解析和 TSV / Rime 导入入口忽略 UTF-8 BOM。未引入新短语导入与词表推音功能。 |
| `33830c3e` | 个人英文词更新为最近一次确认的大小写，同时保留次数与衰减。 |
| `6d408552` | 紧凑存储英文词表，保持查询、首条去重及补全顺序。 |
| `5488f0a1` | 在现有 qingjian-render 中过滤自定义字体的不可绘制轮廓，保留 emoji 位图路径。 |
| `6f2b756f` | macOS panic hook 与回调边界日志省略异常正文，保留诊断位置、调用栈及回调名。 |

代码适配由 DeepSeek V4.1 Flash 子代理执行，主代理审核、集成并完成全量验证。
未替换模型、词库数据、配置或学习文件格式；没有修改候选分组策略和平台快捷键。

## 定制行为的保护范围

- Shift 单击判定、重复事件过滤、左右键与延迟组合键保护、500 ms 时长边界，以及 Caps Lock 只管大小写。
- 英文模式最前层 KeyDown 直通，默认 Shift 大写组句，以及保留大小写的预编辑与原样确认。
- 分段选词最终确认才学习，取消和撤回不留下暂存学习，各输入会话隔离。
- 词语限制前两页、英文补全让出中文首位、完整词保护、动态联合切分和未登录组合。
- Option+Enter 高亮译词、原有 Tab；候选隐藏恢复、Accessory、Space 恢复、Snipaste 层级。
- Emoji 默认关闭，测试版身份、进程、数据隔离，原始按键及连续单引号保留。

## 验证记录

更新前基线：`cargo test --workspace --locked` 共 846 项通过、1 项忽略；
`cargo fmt --all -- --check` 与 `cargo clippy --workspace --all-targets --locked -- -D warnings` 均通过。

更新前通过 CLI 交互独立复现：

- 合成词库仅含「出勤」，小鹤开启 c/ch 与 in/ing，输入 `cuqk` 后选第 1 项，再 `:raw`，仍输出 `qk`。
- 合成词库仅含「蜡炬成灰泪始干」，全拼输入 `ljchlsg` 后选第 1 项，再 `:raw`，仍输出 `lsg`。
- 产品词库 `data/generated/dict.qj` 与现有语言模型下，
  `ou / shangou / hebing / kaifa / yelang / shuru / nihao`
  首选分别为「偶 / 山沟 / 合并 / 开发 / 夜郎 / 输入 / 你好」。

CLI 使用任务目录内独立配置，云联想关闭、不传 `--user-dict`，学习只在内存中完成。
输入法未安装，未读取个人学习文件，未修改系统输入源。
任务日志保存在 `target/upstream-backport-20261111-n2kvwwf8/`，包括更新前输出与产品数据校验值。

## 英文词表的本机对照

产品英文词表共 94,568 条，源文件 2,204,768 字节，
SHA256 为 `e9dce15a87843c69b26fe7a3979a6848d06db50f14617ef217dd3db4cbf1a742`。
旧实现由固定 HEAD 导出，新实现取本轮工作树；二者 `entries()` 全量导出与抽样前缀补全逐字节一致。

两版使用相同编译器，以 `rustc -C opt-level=3 -C codegen-units=1 -C target-cpu=native` 构建独立程序。
每版先丢弃一个预热进程，再交替运行 7 个独立进程，下面是中位数。
每个进程对全部编码各查询 100 轮，每轮同时调用 `get` 与 `frequency`；
补全取确定性抽样、去重后的三字符前缀，各调用 20 轮，limit=8。

| 指标 | 旧实现 | 紧凑实现 |
| --- | ---: | ---: |
| 文件装载 | 19.906 ms | 20.694 ms |
| 装载后进程 RSS | 29,024 KiB | 25,168 KiB |
| 单次 get + frequency | 27.261 ns | 229.396 ns |
| 单次前缀补全 | 1,121.096 ns | 1,158.478 ns |

本次观测到进程 RSS 减少约 3.77 MiB。RSS 在解析完成、查询数组分配前读取，
包含进程基础开销和分配器保留页，不能当成 WordList 自身的精确堆占用，也不能引用上游的「18 → 4 MB」作为本机结果。
二分查询替代 HashMap 后，精确查询变慢；get 与 frequency 合计仍约 0.23 µs。
本轮接受这一空间与查询时间的取舍，补全和文件装载没有实测加速结论。

紧凑条目的 u16 字段长度与 u32 文本位置均检查转换，超长输入返回带行号的错误，避免截断后错误切片。
详细脚本、参数、环境、源码快照、导出结果及原始 JSONL 保存在任务目录的 `wordlist-benchmark/` 中。

## 更新后的验证

- 重新构建 CLI 后，重复上述两组隔离交互，`:raw` 输出均为空，确认 `qk` 与 `lsg` 残留消失。
- 产品词库、语言模型与隔离配置保持相同，七组常用输入以及 `ljchlsg` 的首选均与更新前一致。
  产品词库未额外开启诗词词库，`ljchlsg` 的产品首选仍是「垃圾处理事故」；按键消耗修复用包含目标诗句的合成词库单独核验。
- macOS 独立复测共 75 项通过，隔离 panic worker 在父测试中实际执行；
  两条日志路径均验证不包含示例正文，同时保留位置、backtrace 与回调名。
- learning 独立复测 27 项通过，覆盖最新大小写、次数、最近使用日与重载；既有衰减测试保持通过。
- render 独立复测 12 项通过，包含 mixed TTC 按字面过滤、全不可绘制字体回退、截断字体跳过、emoji 独立加载。
- Core 新增全拼模糊音末音节与前缀候选保留尾串的对照。压力测试以多长度前缀、末尾必败的算法夹具直接调用回溯，
  检查失败状态数大于 100 且不超过输入字节数乘音节数；生产路径没有为测试新增计数器。

字体格式支持按当前锁文件核对：`swash 0.2.10` 的 `src/scale/mod.rs` 调用 skrifa 的 `outline_glyphs()`，
其依赖 `skrifa 0.44.0` 的 `src/outline/mod.rs` 明确有 `OutlineGlyphFormat::Cff2` 与 `from_cff2` 路径，
因此将 CFF2 保留在支持集合。测试用可移植的 sfnt / TTC 夹具验证格式识别与 fontdb 过滤，不等于真实字体的字形绘制验收。
本机为 macOS 15.8.1，没有在含 hvgl 字体的新系统、Windows / Linux 真机或已安装 IMK 中做本轮验收。

最终工作区检查全部通过：

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过 |
| `git diff --check` | 通过 |
| `cargo test --workspace --locked` | 52 个测试套件，共 864 项通过、0 失败、2 项忽略 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过 |

两项忽略分别是原有 `scorer::latency::batch_latency` 和由父测试实际启动的隔离 panic worker。
与更新前相比，默认全量测试新增 18 项通过；原有 Shift / 英文直通、分段确认与取消、会话隔离、
连续单引号、大写预编辑、完整词与联合切分、两页词语和译词快捷键回归继续通过。
结果与日志索引保存在任务目录的 `final-verification.json`、`workspace-tests-final.log` 和 `clippy-final.log`。

## 工作区保留与交付

更新前已有的 `.gitignore`、`tools/macos/README.md` 与
`tools/macos/uninstall-test-input-methods.command` 逐项 SHA256 核对一致；
产品词库、英文词表与语言模型的校验值也未变化。
当前检出分支仍是 `glory_dev`，HEAD 保持 `e1178fb8`，暂存区为空。
本轮修改保留在工作区，未提交、未推送，也没有安装或切换输入法。

建议提交信息（保留提交者身份，Codex 署名按用户规则）：

```text
fix: 选择性回移上游修复并保留定制输入行为

Co-authored-by: Codex <codex@openai.com>
```
