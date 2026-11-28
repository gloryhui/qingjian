# 各 crate 的实现要点

CLAUDE.md 只保留目录地图与规则，每个 crate / app / tool 的实现细节收在这里：入口类型、数据文件、常数、生成命令。
改了实现要同步改这里；与代码冲突时以代码为准。

## crates/qingjian-dictionary

词库（TSV 解析或 `.qj` mmap），键按字节序排好，查询逐音节位置二分收窄（简拼位置按音节块跳扫），
`lookup_pattern`（≥ 模式长度）与 `lookup_exact`（正好等长）同一套实现。词库键以 `v` 表示 ü，
TSV 解析、查询与生成工具把 `lue` / `nue` 统一成 `lve` / `nve`。
TSV 解析与 TSV / Rime 导入识别先去掉文件开头的 UTF-8 BOM，不改变中间位置的字符。
旧 `.qj` 含这些键时，加载器建立规范化的内存词库。新 `.qj` 继续使用 mmap。
辅码码表（`aux_code_table/`，`AuxCodeTable` = `Kind::AuxCodeTable` 的 `.qj`）是另一套存储：`TEXT` 词 arena + `CODE` 码 arena +
`ENTR` 条目（12 字节，词字节序升序、同词相邻）+ `HASH` 词 → 条目区间起点（`qingjian_format::hash`）。查询只有
`AuxCodeLookup::code_with_prefix` 一个方法：候选词逐个问「有没有以当前码段开头的码」。导入 `import_aux_code_table`
解析 Rime `.dict.yaml` 的 `columns`（缺省 text / code / weight）与 `import_tables`（相对主文件目录合表），
「有词无码」与非法码进统计返回、不静默跳过；一个可用条目都没有时报 `NoCodeEntries`。

`CodeTable` 是形码码表（五笔），与词库并列的另一类查表：键是编码本身（`ggll`），不是拼音音节序列，
格式 `词\t编码\t词频`（`assets/wubi/wubi86.tsv`，8.9 万条），按 `(编码, 词频降序)` 排好、`lookup` 二分定位前缀区间。
编码打全的词（`exact`）排在同前缀的更长编码词前面，这就是一级 / 二级简码的取法，不需要另做简码表。
与词库的一处关键差别：码表没有 `.qj` 容器，只读 TSV。

`WordList` 用连续文本缓冲和紧凑位置条目存放英文词表，原样词等于小写编码时共用文本。
精确查询与前缀范围用二分，补全按词频降序、同频按编码字节序；同编码仍取源文件第一条。
位置与长度转换先检查边界，超过 u32 文本空间或 u16 单字段长度返回带行号的解析错误。

## crates/qingjian-core

候选上屏的按键对齐优先完整消耗整段模糊音变体，简拼回溯允许 `ch` 分别匹配两个音节的声母；
失败状态按输入位置与剩余音节数缓存，避免重复回溯。保留选词边界的连续单引号消耗、双拼键数换算与最终确认学习事务。

2026-11-11 的后续适配在现有 Query / 联合切分上接入双拼落单键整词保护、紧凑 EmojiTable、
UUID / 时间戳与日期快捷候选，以及自定义短语时间变量，验证范围和上游来源见
[剩余更新整合记录](upstream-remaining-integration-2026-11-11.md)。
生成候选在同一组句中保持稳定；`Engine::expression_input` 供各壳区分算式字符与生成关键字后的数字选词。
日期快捷前三种写法靠前，其余放在末尾；不改变默认关闭 emoji、两页词语或自定义短语固定位置的约定。

整句候选不再由「parser 前 N 条切分」决定：`engine/query/joint.rs` 分三步。**廉价证据**（`cheap_evidence`）对**每条**有资格的切分各算一份——只用已经排好的词级候选 `items` 沿这条切分贪心找最长的可选词，零额外词库查询、不看 parser 名次，排序是覆盖率 → 平均词长 → 强度（覆盖率必须第一，否则局部一个长词会压过覆盖更完整的切分）。注意 `items` 只覆盖整段命中与从头开始的 prefix 命中，**不是完整词图**，中段词证据它看不到；拿到探针名额后整段窄搜索走真词格，那里看得见。**整段探针名额**（`select_probe_candidates`，上限 `JOINT_PROBE_LIMIT` = 4）按这份证据分配：先给每个采样签名（音节数 + 不完整音节数）一个代表，再按证据全局填满；采样签名只是采样、不是语义等价类，同签名的成员各自带证据竞争。拿到名额的切分跑一次整段窄搜索（单前驱、无路线串，复用同一张词格缓存）。最后 `plan_joint_segmentations` 按探针分挑出真正做多路径搜索的切分——探针最高分、parser 首选、**音节边界**不同的代表各占一个保底名额，落后最优探针超过 `JOINT_PROBE_SLACK` 就停。没有神经重排时探针结果直接当最终结果（`k = 1`），不再跑第二遍。用户用 `'` 分开的合法完整音节直接固定为该音节。`engine/query/joint.rs` 只在实际首选与读音一致时把切分放到 `Query.segmentations[0]`；已有完整词的词级个人选择和上下文排序保留。整句插到候选最前之前要过 `should_prefer_complete_word`：只要词级候选里有一条覆盖整段读音的完整词，整句就不抢位；放行要求是**本输入串下明确选择整句的次数严格超过所有覆盖整段读音的完整词**（`Learner::choice_weight`，整句上屏与 `finish_buffer` 都记这条）；同次数优先完整词，前缀词的选择次数不参与比较。仅检查整句次数大于零会让旧误选长期压住后来更常选择的完整词，见[阿里云首位回归](aliyun-top1-ranking-2026-11-12.md)。`Conversion::personal_bonus` 是路径上逐词累加的（子词词频 / 个人 n-gram），不再放行——否则常选 `的`、`一个` 就能让 `的一个` 顶掉 `第一个`（[Issue #16 记录](issue-16-top1-guard.md)）。

`engine/query/composed.rs` 出**未登录组合候选**：词库里没有整词、由两个词库词拼出来的组合（`野狼`、`藤壶`、`云豹`）。**准入不看「这两个字有没有在别的词条里一起出现过」**——那个信号回答不了「这次输入是不是就要这个组合」，`藤壶`/`云豹`/`纸杯`/`纸伞`/`石阶` 都是正常汉语组合，不能因为没有共现词条就不给候选。准入是结构条件 + 分数条件：只按**敲的原样读音**建格（模糊音 / 敲错变体拼出来的不算新词）、两个部分都是词库词、完整覆盖、无占位、路径分不落后最优路径 `COMPOSED_MARGIN` = 10 nat；最优路径整段已经是一个**常用**完整词（词频 ≥ `COMPOSED_DOMINANT_WORD_FREQUENCY` = 3000，`你好`/`中国`/`蛋糕` 这一档）时整批不出，整词生僻（`夜郎` 83 次）或整段没有完整词（`teng'hu`）时才出。排序键 =（这个输入串下用户选过的次数, 路径分 + 共现加成 `COMPOSED_SUPPORT_BONUS` = 6 nat），最多 `COMPOSED_CANDIDATES` = 3 条，插在覆盖整段输入的完整词之后且**永远不占第一条**。共现索引只用来排序，从静态词库懒建一次（约 830 KB），`set_extra_dictionaries` 会让它失效重建。组合候选是 `CandidateKind::Chinese`——`Sentence` 会让 `commit::sentence_words` 用 parser 首选重算路径，重算不出时整条学习链会断。上屏后与普通词一样记词频与选择次数，自动造词仍走原有规则，神经分不参与其中。`Engine::last_joint_stats()` 给出每次查询的切分 / 探针 / 词格 / 路径 / 组合数，`joint_bench` example 量稳态与首次查询开销，见 [Issue #13 记录](issue-13-joint-oov.md)。神经模型启用时，`sentence/viterbi/` 把词路径传过后续词格，`sentence/diversity.rs` 按路径前缀逐层保留共同前缀后的分歧。不同输出文本竞争六条重排名额，同文本的束内词路径留在同一组，分别保留静态分、个人证据、选择加分与代价，按神经公式重算后才决定该文本的有效路径。跨切分合并按不同文本分配名额，并把已选文本的各条路径送入统一重排。旧整句入口与联合入口均先按完整路径池最高总分和 `neural_margin` 确定文本组资格，再分配重排名额。`SearchDiagnostics` 与 CLI 的 `path_trace` 示例可按需查看词格、静态/兜底/个人分数、前驱竞争和剪枝；`issue8_async_bench` example 用受控后台 scorer 量逐键开销。无神经模型时仍只输出静态路径的首选；静态 bigram 无法可靠表达较远的句内语义，见 [Issue #8 诊断](issue-8-joint-decoder.md)。

模块：`composition`（缓冲区与光标；中文模式下 Shift+字母按小写进 `buffer` 参与匹配、大写记在 `shifted`，`typed_text` 还原后用于原样上屏）/ `parser` / `correction`（拼写纠错：整段一处编辑的候选纠正 + `typo` 音节级敲错变体表，后者进整句词图当带代价的边）/
`candidate` / `ranking` / `shortcut` / `sentence` / `fuzzy` / `shuangpin`（双拼：七套方案键位表、键 → 全拼解码与消耗换算）/ `zhuyin`（大千注音：键 → 注音符号 → 拼音，`[general] zhuyin` 开关，声调只判音节完整不进查询）/ `emoji` /
`english`（英文模式候选）/ `engine`（`query::EnglishTail`：句末英文词并入整句，`woxiangxuehaorust` → 我想学好rust，尾段也像拼音时按分数与拼音读法比）。
辅码（`engine/aux_code.rs`）：`Engine.aux_code: Option<String>` 是码段（`None` 拼音态，`Some("")` 刚触发或删空停在辅码态——`Engine.aux_keep_empty`，配置 `[general] aux_code_keep_empty` 缺省开），
不进 `Composition`；`aux_trigger`（配的触发键 + 光标在段尾 + 作用域能完整切分 + 双拼韵母键优先）、`enter_aux`、
`push_aux_code`（只收 a-z）、`clear_aux`；退格在辅码态内部分派（删码；删空按 `aux_keep_empty` 停在辅码态或回拼音态，空码段再退格退出），`commit_with` / `take_raw` /
`punctuate` / `clear` 都收尾清码。查询在 `rank` 之后**反向过滤**：候选词逐个 `AuxCodeLookup::code_with_prefix`
（码表在 `Engine.aux_codes`，`set_aux_codes` 注入），不命中的隐藏，命中的按「完全匹配码 > 码长降序 > 原词频序」
重排（stable sort 保住原序），命中码（没在筛码时是词的首条码）写进 `Candidate.aux_code`；码段非空时跳过整句 / 英文 / 快捷 / emoji / 自定义短语
与云联想。preedit 分段多出 [触发键 `Typed`][码段 `MarkedKind::AuxCode`]，见 `Query::marked_segments`。

形码（五笔）在 `engine::query::code`。`Engine` 上有两个开关：`set_code_table`（码表）与 `set_phonetic`（拼音侧参不参与），
在 `query_inner` 进切分之前按这两个分派——只有拼音 / 只有形码（`query_code`）/ **两边都开（`query_mixed`，混输）**。
编码按前缀查表，`CandidateKind::Code` 的候选 `syllables` 为空、上屏吃掉整段作用域（`whole_scope`）。
混输是「拼音那条 Query 前面插上形码候选」：拼音读不出来时（`ggll`）整个按形码走，两边都空才算错；
按文本去重，编码打全的形码词在前、拼音居中、只命中前缀的形码词垫后（一律形码在前的话 `kai` 的首选会变成编码 `kaik` 的词）；混输下模式键同双拼换成大写，四码以内不做拼写纠错，且五笔码最长 4 位、第 5 个字母起自然只剩拼音。
拼音那套在纯形码下全部不适用，靠 `modes()` 返回 `ModeKeys::LETTERLESS` 与 `active_correction` 直接返回 `None` 关掉；
译词标注、生词记录、输入日志、用户选择学习与个人 n-gram 仍照常工作。
`Engine` 是对外唯一门面，`Translator` / `Learner` trait 在 `engine` 模块；词库是「主词库 + 附加词库（`set_extra_dictionaries`）+ 用户词」的列表；繁体输出（`traditional` 开关与 `traditional_map` 映射）依赖 `ferrous-opencc`（`s2tw`）在出候选与上屏边界转换，内部保持简体。
- Emoji 表仍由各壳加载；`Engine.emoji_candidates` 缺省 `false`，`set_emoji_candidates` 可热切换，`engine/extras.rs::insert_emoji` 的统一入口先检查开关，覆盖中文和英文查询而不改开启时的插入顺序及数量。配置 `[general] emoji_candidates` 缺省关；macOS「候选窗口」页可切换，Windows 配置热加载更新，Linux Server 与 CLI 启动时读取。
- 拼音显式分隔符由 `parser::segment` 切开音节；`engine::commit::align` 对齐候选时跨过连续 `'`，并把已选部分后的分隔符计入上屏消耗字节数，避免分次选词后把分隔符留作下一段输入的开头。`take_raw` 仍保留原样分隔符。
- 中英混输的英文词位置：`Engine::set_chinese_first`（配置 `[general] chinese_first`，缺省关）关着时拼音不像话的输入英文排第一（`extras::insert_english`，
  用户老选中文词时仍让中文在前），开着时整句先插、英文词紧随其后排第二（`query_inner` 里两步的先后按开关掉转）。只有整段恰好是英文词时才能凭拼音不像话抢首位；纯前缀补全（如 `wod` → Wodehouse）排在已有中文候选之后，没有中文候选时仍排第一；句末英文词并入整句（`EnglishTail`）不受它影响。
  缺省关是回放定的（9241 词 / 269 条英文上屏：缺省开英文首选 82.5% → 7.1%）。
- `custom_phrase::merge_replacements` 把平台给的「输入码 → 短语」表（macOS 系统文本替换）并进配置里的自定义短语：每条占该码最靠前的空位（1–9），
  输入码不是小写字母、已有同码同文本、九位都满的跳过；Core 不管数据从哪来。
- 拼写纠错（`correction`）：整段一处编辑的变体里相邻换位允许末尾音节没敲完（`loose_segmentation`，`mignt` → `ming t…`；
  有「每个音节都完整、末尾不是落单单字母」的变体时残尾变体不参与，免得 `keyyi` 的 可以 被 `ke yi y…` 抢走），
  纠正之间比较时换位减 `TypoCosts::correction_transpose_discount`（1 nat，CLI `--tune correction-transpose=`），与原样比不减；
  2026-09-15 回放 283 词 / 23 句：词首选 89.0%、整句 82.6%，与改前持平（折扣若也用在与原样比，`zhongwne` 会误纠成 中文，整句掉一条）。

`EngineSession` 保存可挂起的组句、标点、历史与学习链，`Engine::swap_session` 在同一个引擎里交换输入状态，共用词库与落盘服务。切换上下文时清除查询及异步预测缓存，并由平台恢复各自私密状态。

`Engine::raw_preedit()`（`engine/raw/`）只读返回 `RawPreedit { text, cursor_bytes }`：完整未上屏组合及 UTF-8 字节光标，与随后 `take_raw()` 共用文本生成，保留大小写、显式分隔符及光标后的剩余内容，不包含待处理辅码；不运行候选查询、不学习、不记日志、统计、历史或展示回报。

注音继续输出符号；光标按解码单元内按键前缀产生的符号数映射到完整单元的同序字符边界，轻声先敲时采用逻辑位置，一声空格不占显示字符。未知键仍按原解码规则聚到尾串，其光标跟随输出位置而可能不单调；首位固定 0，末位固定完整文本长度。`take_raw()` 的提交和清理顺序不变。

`Query` 的行内预编辑与候选窗分段在全拼、英文兜底、表达式、问字与直输路径使用 `Composition::typed_text` / `typed_scope` 保留 Shift 大写；光标后的全拼也按小写切分、原样字母显示。`join_marked_typed` 对齐音节时跳过显式分隔符，避免大小写还原错位；直输候选本身也与原样提交一致。

`Engine::discard_input` / `EngineSession::discard_input` 用于隐私能力变化时无痕清理输入，包括透传缓冲、学习链和暂存词汇曝光；`set_private` 只切换写入开关，保留已输入的组句。

macOS 分段选词使用 `Engine::select_candidate`：未选完的词连同原始 Composition、查询摘要与辅码放进 `engine/selection`，不提前提交或学习；`backspace` 优先撤销一段，尾部修改保留。`Query` 的 marked text、分段光标与 `raw_preedit` 包含暂存前缀。整段选完、原样确认、译词或云端整句确认才重放已有学习路径，取消直接丢弃暂存。
macOS 配置把两页候选的上限（扣除第一页云端格数）传给 `Engine::set_word_candidate_limit`；Core 查询保持前部排序，超限的词库候选仅保留单字中文或形码，日期、时间等 `Shortcut` 尾项仍可翻到，英文模式不截断。Windows、Linux 未设置该上限，延续原有分页。
`[shortcut] commit_translation` 缺省 `option+enter`，macOS 只在组句中匹配精确修饰键，并把主回车与数字键盘回车视为同键；高亮项的第一条译文通过 Core `commit_translation` 提交，没有译文不改变组句。原有 Tab 与数字译词键不变。

## crates/qingjian-translate

`Glossary`，本地 TSV 释义表（词性 + 译文）；`LevelTable`，词汇等级表（`assets/levels/levels-{en,ja}.tsv`，CEFR A1–C2 / JLPT N5–N1，
`uv run tools/corpus/levels.py` 从 `data/levels/` 的原始 CSV 生成，来源与许可见 `assets/levels/README.md`），「统计」页按级数词汇用，不进候选。

## crates/qingjian-learning

- `FrequencyLearner`：用户选择次数（`user.tsv`）、按输入串记的选择次数（`user-choices.tsv`，用于计数和自动造词）、用户词（`user-words.tsv`，主词库同格式，
  Engine 与主词库一起查）、个人英文词（`user-english.tsv`，回车原样上屏的英文词与选过的英文候选，与随包英文词表一起出候选且在前）、
  个人敲错表（`user-typos.tsv`，接受过的 (敲的, 要的) 音节对，词图敲错边与整段纠错的代价按它打折）与个人 n-gram（`user-ngram.tsv`，Core `sentence::UserNgram`，
  二元 + 三元在线计数，整句转换与词级排序里与静态模型插值；Tab 接受的云端整句按 `sentence::segment_text` 切词后也记；
  连着选出的两个词记够次数自动造词进用户词，一段拼音分几次选完的合成词记两次也造）。
- 个人英文词以小写编码去重，每次确认更新展示大小写，原有次数、最近使用日与衰减继续累计；落盘格式不变，私密输入仍由 Engine 阻止学习。
- `InputLog`：输入日志（`input-log.jsonl`，每次上屏一行：敲的键、切分、看到的前几个候选、选了第几个、来源、纠错、撤销，
  Core `InputLogger` trait 的落盘实现，`[general] input_log` 缺省开，只写本机，给离线回归评测与个人模型用）。
- `UsageStats`：输入统计（`usage.tsv`，按天记汉字 / 中文词 / 英文词 / 上屏次数，Core `UsageMeter` trait 的实现，Engine 每次上屏 `Usage::of_text` + 按来源定词数，
  整句按 `segment_text` 切词数；与输入日志无关，偏好设置「统计」页显示，`book_scale` 折成几本《某书》）。
- `VocabularyBook`：词汇记录（`user-vocab.tsv`，Core `VocabularyTracker` trait 的实现：学习语言的每条译词看到过几轮 / 上屏过 / ⌥+数字 打出过几次；Core 私密输入统一跳过曝光和提交写入，但仍可读取已有记录用于排序和生词标记；
  Engine `annotate` 据此填 `Sense::fresh`，看到轮次不到 `FRESH_UNTIL` = 3 的译词壳里画橙色；「看到」按上屏那一刻屏幕上那一页算，壳每次画完 `Engine::note_displayed` 告知当前页）。
- 同输入串近期偏好独立存 `user-preferences.tsv`：同键新选择前的证据每次乘 0.8，按 30 日半衰期衰减；迁移旧选择时同键总种子不超过 6。
  `SelectionIntent` 区分主动改选/主动首选/默认确认/隐式确认（3/2/1/0.25），分段确认后才记学习，撤回按事件 ID 退回。词级结构档内按有效偏好概率与上下文概率插值（置信度先验 3，最大个人比例 0.75），完整词保护比较整段输出的有效证据。
- 各表落盘走 Core `storage::write_atomic`（临时文件 + fsync + 改名），加载按行容错（坏行警告跳过，真读不了壳退回内存学习），
  壳激活期间每 60 秒 `Engine::flush_learning`；IMK 回调边界 `imk::catch_panic` 拦 panic、缓冲区字母原样上屏（见 architecture.md「崩溃不丢」）。

## crates/qingjian-predict

- 联想、释义兜底与连接测试通过同一个聊天封装处理格式和可选参数兼容。仅在服务明确拒绝参数时逐级调整并缓存；
  一次调用的超时覆盖全部兼容尝试，鉴权、余额、限流与网络错误不触发兼容降级。
- `CloudPredictor`：`Predictor` trait 的网络实现（async-openai，OpenAI 兼容接口，默认 DeepSeek），后台线程防抖 / 缓存 / 超时，`submit` / `poll` 非阻塞。
  `PredictConfig` 是配置的 `[predict]` 分节。只在组句中联想，一次请求给云端词（容错校验后补进候选第一页末尾 `[predict] slots` 格，缺省 2，不预留不占位，
  前面的本地候选不挪；排布在 Core `CandidateLayout`）和整句补全（preedit 右侧，Tab）；上屏后不联想，本地历史不进请求。
  简拼（半数以上音节是缩写）的请求 `max_items = 0`，只求整句补全（`prediction::mostly_abbreviated`）：按声母凑出来的词大多是生造词，
  拼音校验又按首字母序列匹配放行缩写，拦不住；问字模式的答案不受这条限制。
- `CloudGlossFiller`：释义兜底（Core `GlossFiller` trait，与 Predictor 分开的线程与通道，攒 1.5 秒 / 8 个词发一次，问过不再问）：
  随包释义表没有的词库词 / 云端词上屏后入队，结果壳每秒 `Engine::poll_glosses` 经 `Translator::learn` 写进 `qingjian-translate::PersonalGlossary`
  （`user-glossary-<语言>.tsv`，`LayeredTranslator` 个人表优先）；随云联想开关一起开。
- 问字键（缺省 `u`）开头是问字模式（`PredictionKind::Question`，答案带读音、不校验拼音），`?` 开头要 `ModeKeys::question_mark` 开着才算（配置 `[shortcut] question_mark`，缺省关，壳用 `Engine::takes_question_mark` 决定空缓冲区的 `?` 是入口还是标点）；`PredictionKind::Translate` 是壳里快捷键触发的「翻译选中文字」
  （双向：汉字为主译成学习语言，外文译回中文，`prediction::translation_target`），译文走结果的 `sentence`。

## crates/qingjian-format

`.qj` 数据容器（`Container` mmap 读、`Writer` 写、`Table<T>` / `Text` 零拷贝视图、`hash` 可落盘哈希索引、`Metadata` 名称 / 许可证 / 署名）。
词库与语言模型都能 `write_qj` / 从 `.qj` 打开，启动 50 ms；`cargo run --release -p qingjian-dict-convert -- pack dict|lm --name … --license …`
生成 `data/generated/{dict,lm}.qj`，`bundle.sh` 在 TSV 更新时自动重打并只把 `.qj` 打进包。设计见 `docs/design/architecture.md`「数据文件：`.qj` 容器」。

## crates/qingjian-neural

`CharScorer`，Core `sentence::SentenceScorer` trait 的实现：candle 加载字级 Transformer（GPT-2 风格 decoder，训练仓库（本地 `../train`，私有，不在本仓库）导出的
`model.safetensors` + `config.json` + `vocab.json`），给「前文 + 整句」按字累加 log 概率；前文的每层 K / V 缓存（`PrefixCache`），
同一段前文只算一次，每个候选只算自己那几个字（64 字前文 × 8 条 28 ms，Metal）。features `accelerate` / `metal` 换后端，壳用 `metal`。

Engine 侧在 `engine/rescoring/`：接了打分器就取多样化 Viterbi 路径中最多 `RESCORE_PATHS` = 6 条按 `路径分 + λ·(神经分 − 静态二元分)` 重排（λ `NEURAL_WEIGHT` 0.5，
个人 n-gram / 用户加分 / 代价不动），分走「前文 + 文本 → 神经分」缓存 `NeuralCache`；同步打分器（`with_sentence_scorer`，CLI 评测）当场补分，
异步的（`with_async_sentence_scorer`，后台线程 `RescoreWorker`）查询不等模型：缺分的记下来，壳停键后 `request_rescoring`、`poll_rescoring` 到了再 `query` 一次。
前文优先用壳给的应用光标前文（`set_rescoring_context`），没有用本会话最近 64 个上屏字符。CLI `--neural <导出目录>`（`--neural-weight` / `--neural-context` / `--neural-async`）。

## crates/qingjian-lm

`BigramModel`，Core `sentence::LanguageModel` trait 的实现，从 `data/generated/lm.qj`（或 `lm-unigram.tsv` / `lm-bigram.tsv`）加载
（没有这两个文件就退化为一元词频整句）。数据由 `tools/corpus/parquet_to_text.py`（uv 脚本，HF parquet → 简体纯文本）加
`cargo run --release -p qingjian-dict-convert -- bigram --phrases assets/lexicon/phrases.tsv --phrases assets/lexicon/domain_words.tsv --brand assets/lexicon/brand.tsv --brand assets/lexicon/mixed_words.tsv data/corpus/*.txt` 生成；语料在 `data/corpus/`（gitignore）。
短语层不当 token 统计（分词时摘掉、统计完按成分合成一元 / 二元，短语得分等于原来两个词的路径，见 `bigram.rs` 模块注释），品牌词按给定次数写进一元与句首二元。

## crates/qingjian-platform

输入方案是**两条独立的轴**：`Scheme`（拼音侧：全拼 / 双拼七套 / 大千注音 / 关，`[general] scheme`）
与 `[general] wubi`（形码侧：空为关 / `wubi86`）。两边都开就是**混输**（`GeneralConfig::mixed`）。
`scheme_label(pinyin, wubi)` 是状态条显示的方案名（形码在前），做成自由函数而不是存进 `RouterConfig`——
存了会与那两项冗余、手搓配置的地方就漂移（状态条那条测试正是这么发现的）。

演进：2026-09-16 之前是 `shuangpin` + `zhuyin` 两个键表达同一个维度，先并成单选的 `scheme`，
同一天又拆成两条轴（单选的 `scheme` 表达不了混输）。旧键（`shuangpin` / `zhuyin` / `scheme = "wubi86"`）
都还在读、文件不自动改写。


`Config`（TOML 配置文件，`[general]` / `[shortcut]` / `[fuzzy]` / `[dictionaries]` / `[apps]` / `[predict]` 分节，首次运行写模板，
`set_value` 用 toml_edit 原地改键保留注释；`[model] enabled` 本地整句模型开关，`LocalModelConfig`；
中英模式两项：`[shortcut] switch_mode`（`SwitchKeys`：勾选 shift / control / ctrl+alt+space，可多选，老配置的单个字符串照读）与 `[general] english_mode`（内置英文模式总开关））；
`key_tap::KeyTap` 是修饰键单击状态机（目前只有 macOS 用）：喂 `ModifierEvent { switch, slot, bare }`——`slot` 是左 / 右键位（聚合标志分不出左右），
`bare` 是按下那一刻没搭着别的修饰键；抬起时只剩那一个键位才算一次单击，`interrupt` 作废普通键插进来的那次，`resync` 拿聚合标志清掉漏了抬起的键位；`is_held` 只读物理键位，用于平台层过滤重复事件。
`Config::migrate_macos_pure_english` 是 macOS 升级时的一次性迁移（改 `[general] english_candidates`，靠配置同目录的印记文件保证只检查一次）；
`extra_dictionaries` 列出 / 加载随包领域词库与用户 `dicts/`
（mac 壳与 Windows Server 共用，同名 `.qj` 优先于 `.tsv`）；`code_tables` 同构地列出 / 加载随包根 `codes/` 与用户 `codes/` 的码表
（`[aux_code] disabled` 是黑名单，`[general] aux_code_key` 缺省 `;` 且校验后退回缺省、`aux_code_show` 是显示码开关）；
`protocol` 模块是 Windows Server ↔ TSF DLL 的 IPC 协议类型
（`ClientMessage` / `ServerMessage` / `Frame` / `PreeditSegment`，全 serde，两端共用，见 `docs/design/architecture.md`「Windows：TSF」；
`PROTOCOL_VERSION` = 7（v7 加任务栏图标右键菜单的 `Indicator`），`PreeditKind::AuxCode` 对应 Core 的 `MarkedKind::AuxCode`，`Frame.aux_code_show` 随帧下发显示码开关）。

## crates/qingjian-render

横排矩阵：`Frame::columns` 不为 0 时 `Layout::Horizontal` 走 `renderer/matrix.rs`（列宽用帧里的 `column_ems`，Core `Grid::column_ems` 按整份候选估、
单格封顶 `MAX_CELL_EMS` = 4 字宽，滚动时窗口不跳；网格下固定一行信息，放不下的截断）；视口与高亮移动在 Core `candidate::layout::Grid`（`GRID_ROWS` = 6），
预览示例里有 `matrix-horizontal` 场景。mac 壳里这套按键由 `[general] horizontal_grid`（缺省关）加横排两个条件一起开（`Host::grid_keys`）。

自绘渲染器：候选窗一帧 + 主题 → 预乘 RGBA 位图，tiny-skia 栅格 + cosmic-text 文字（fontdb 按平台清单只加载几个字体文件、不扫系统），
自己解析 `trak` 字距表、按主题 gamma 加深笔画；cosmic-text 打了 `opsz` 光学字号补丁（qingjian-team/cosmic-text 分支 `qingjian-opsz`，workspace `[patch.crates-io]` 钉 rev）。
`examples/preview.rs` 出 PNG 与真机截图并排比、`--measure` 与 AppKit 对宽度。mac 壳 `candidates/bitmap/` 贴位图，`[general] renderer = "system"` 切回 AppKit 绘制
（过渡期退路，偏好设置「候选窗口」页可选）；`[general] font` 是候选窗字族名（空为系统字体，`bitmap/font_files.rs` 用 CoreText 按字族名找文件只加载那几个，没装就回系统字体；
设置页 `preferences/font_picker/` 是搜索框 + 列表）。设计与验收见 `docs/design/rendering.md`。

macOS 候选面板默认在 `kCGPopUpMenuWindowLevel`（101）；Snipaste（`com.Snipaste`）截图标注时临时升到 103，高于截图覆盖层 102，其他应用仍用默认层级。换 Space 重建面板时保留当前层级。
自定义界面字体与系统脚本文字字体共用轮廓过滤：逐个字面识别 `glyf` / `CFF ` / `CFF2`，
混合 TTC 中不可绘制的字面也从 fontdb 移除，由后备字体承接；emoji 位图仍走独立加载路径。

## crates/qingjian-update

检查更新（设计见 `docs/design/update.md`）：`index/` 是索引的类型、下载（`fetch.rs`，复用 workspace 的 reqwest + 单线程 tokio，20 秒超时、2 MB 上限）与验签
（`signature.rs`，`PUBLIC_KEYS` 列表，`verify_strict`）；`checker/` 是调度（`Checker::poll` 由壳的每秒定时器调，到点起一次性线程）、落盘状态 `UpdateState`（`update.json`，先写临时文件再改名）
与查到的结果 `Available`。`Version` 自己实现语义化版本比较，不引 semver。`[update]` 配置与 `UpdateChannel` 在 `qingjian-platform`。
`examples/check.rs` 手动走一遍；`tools/release-sign` 是发版侧的 keygen / sign / verify。

## apps/cli

测试工具，`cargo run -p qingjian-cli -- kaifa`。

- `--predict` 强制开云联想并等结果打印，交互模式下上屏后也联想。
- `--wubi <码表>` 用形码码表（`词\t编码\t词频` 的 TSV）替代拼音：按键当编码按前缀查表，候选不带音节，上屏吃掉整段编码。
- `--typing` 逐键计时（性能测试用 release 构建跑，目标每键 10 ms 以内）。
- `--chinese-first` 打开中文优先（`[general] chinese_first = true` 的排法），配合 `--replay` 比两种英文词位置。
- `--replay <input-log.jsonl>` 回放评测：把日志里每次上屏的键重新喂给引擎，按来源算首选 / 前五命中率、平均名次、不在候选的条数，打印没命中的例子（`--misses N`）；
  只在内存里学习不写文件，加 `--user-dict` 可带上现有学习数据。
  **按日志记的方案逐条切换**（`replay/scheme.rs` 的 `SchemeSwitcher`，读每条的 `scheme` 字段）：整份日志通常只有一套方案，
  所以只在方案串变化时才换码表（`Engine::set_code_table` 收所有权，换一次要克隆 8.9 万条）。日志里是形码但没给 `--wubi` 时，
  那部分只计数——拿拼音的读法喂形码的键会算出看着像真的、实则无意义的命中率。
  含触发键的日志行按壳那样逐键重喂（进辅码态、码段进码段），
  并多打一行「辅码选词 N 条，其中同拼音纯输入首选命中 M 条」（学习闭环的尺子）。
- `--aux-table <路径>`（可多次）装辅码码表（`.qj` 或 `词<Tab>码` TSV）；交互模式与查询模式都按壳的方式逐键喂入，
  配的触发键进辅码态、之后的字母进码段，候选行会带上命中的码。
- `--tune 名=值`（逗号分隔）覆盖个人 n-gram 插值与敲错代价的常数扫网格（名字见 `apps/cli/src/tuning.rs`，Core 侧是 `Engine::set_interpolation` / `set_typo_costs`，壳只用缺省值）。
- `--eval-text <文本>...` 装了码表（`--aux-table`）时多打一行码表覆盖率：词频前 10,000 与全库两段命中比例（与导入统计同源）。
- `--eval-text <文本>...` 整句评测：把用户自己写的中文文本按标点切句、按词库读音转成全拼，冷启动喂给引擎看整句能不能还原原句
  （首选命中率 / 字准确率 / 查询耗时；不依赖日志里当时选了什么，给整句排序与语言模型的改动当尺子），`--eval-save` 冻结成 `句子\t拼音\t上文` 三列文件，
  之后直接 `--eval-text` 它保证比的是同一份句子（本机的在 `data/eval/sentences.tsv`）。排序、整句、纠错的改动先跑它们再合。

## apps/macos

入口在构造候选面板前初始化 NSApplication 并设为 Accessory，既无 Dock 图标又允许窗口显示；偏好设置关闭仅收起该窗口，不切回 Prohibited。后者会让候选查询和 marked text 正常但 orderFront 无法显示面板。启动日志包含包版本与激活策略。
候选显示前若 `NSApplication.isHidden` 为真，先 `unhideWithoutActivation` 恢复整个应用，不激活输入法、不抢当前输入框焦点；安装脚本只用 `open -g` 后台启动，避免 `-j` 的隐藏标记。
`cargo run -p qingjian-macos --example candidate_visibility --locked` 显式执行三轮窗口冒烟，不登记输入源、不读用户数据；通过 `QINGJIAN_WINDOW_REPORT` 可保存结果。完整故障复现需要把例程二进制放入带 `LSBackgroundOnly=true`、`NSPrincipalClass=NSApplication` 的临时 app 后用 NSWorkspace 启动（可设 `hides=true`、`activates=false`）；普通命令行进程的 orderFront 可能自行解除隐藏，不能代替后台 app 回归。2026-10-23 在 macOS 15.8.1 验证：后台 app 中去掉 unhide 恢复逻辑，第一轮即因仍隐藏失败；保留逻辑后三轮均恢复且前台焦点未变。
候选面板先 `orderFront(None)` 恢复显示，再 `orderFrontRegardless` 调整前后顺序；判断恢复成功需要同时满足 `isVisible` 与 `isOnActiveSpace`，仅处于当前 Space 不能证明窗口已显示。不可见或不在当前 Space 时重建面板，并保留视图、外观与窗口层级。2026-10-23 在 macOS 15.8.1 的 TextEdit 复现并验证：原路径有 marked text 但无候选，修正后可重复显示、空格上屏与再次输入；Option+Enter 输出 optimize，第三页单字，分段选词退格恢复。

IMK 输入法，源码按 `app / host / imk / candidates / menubar / preferences` 分目录。
panic hook 仅记录位置与 backtrace，`imk::catch_panic` 仅记录回调名，不格式化异常正文；仍保留取消待定切换、注销定时器及缓冲区原样上屏的善后流程。

- 控制器必须覆盖 `recognizedEvents:`，订阅 `KeyDown | FlagsChanged`，否则 IMK 的默认声明只有 `KeyDown`，
  Shift / Ctrl 的单击状态机收不到修饰键事件。订阅非默认掩码后 IMK 不再提供默认鼠标提交，另订阅三种鼠标按下事件，
  在 `dispatch_event` 中把未完成拼音原样上屏并返回 false，让点击继续交给应用。

- 输入法菜单（状态项 + 系统输入源菜单）与偏好设置窗口都是配置文件的前端：只写 `config.toml`，`Host::apply_config` 一条通路热加载，激活期间每秒看一次文件 mtime。
  输入方案（`[general] scheme`）也在这里装配：双拼 / 注音设给引擎，形码额外按 `paths::code_table_path()` 挂码表
  （用户目录 `wubi/wubi86.tsv` 优先，包里 `Resources/wubi/` 兜底；找不到只警告并按拼音跑）。
- `apps/macos/scripts/bundle.sh --install` 打包安装到 `~/Library/Input Methods/`（开发用），`--pkg` 做分发用的 pkg（装 `/Library/Input Methods/`，postinstall 等旧进程退出后以登录用户身份启动新版，确认后台进程存在，再跑 `qingjian-macos --register`
  注册、启用并切成当前输入源；签名 / 公证靠 `QINGJIAN_SIGN_IDENTITY` / `QINGJIAN_INSTALLER_IDENTITY` / `QINGJIAN_NOTARY_PROFILE`，没设就 ad-hoc；`QINGJIAN_TARGET` 指定架构，
  成品 `target/pkg/qingjian-<版本>-macos-<arm64|x86_64>.pkg`）；`scripts/uninstall.sh` 卸载。
- 本机共存测试：`bundle.sh --test --pkg`（或 `--test --install`）生成 `QingjianTest.app`，输入源显示「青简测试版」；测试包关闭 bundle 版本大小检查，允许跨分支或 squash 后覆盖测试版，避免提交数下降导致跳过载荷；
  bundle / pkg ID 为 `app.qingjian.inputmethod.test`，IMK 连接名与 `.Hans` 模式 ID 同步切换，进程名为 `qingjian-test`。
  `app::bundle::user_directory_name()` 按主 bundle ID 选择 `QingjianTest` 数据 / 日志目录；正式版仍为 `Qingjian`。
  测试包的安装后脚本与随包卸载脚本只操作测试版；安装包为 `target/pkg/qingjian-test-<版本>-macos-<架构>.pkg`，版本带 `-test-<打包时间>`，区分同一提交的多次本地改动。
- 日志在 `~/Library/Logs/Qingjian/`（按天分文件留 7 天，删了会重建），用户数据与配置在 `~/Library/Application Support/Qingjian/`。
- 配置项：云联想 `[predict]`（偏好设置「云服务」页有「测试连接」按钮：`qingjian_predict::ConnectionTest` 起线程发一条最小请求，`Host` 用独立定时器 `CloudTestMonitor` 轮询结果显示到窗口底部；
  `reasoning_effort` 缺省 `none`，DeepSeek V4 默认思考，不关正文为空）；模糊音 `[fuzzy]` 默认都关；`[general]` 学习语言（`off` 不显示译文）/ 每页候选数 / 翻页键 / 外观 / 竖排横排 / 拼音显示位置 /
  中文优先 `chinese_first` / Emoji 候选 `emoji_candidates`（缺省关）/ 双拼方案 `shuangpin`（小鹤 / 自然码 / 微软 / 搜狗 / 智能ABC / 小浪 / 首道，空为全拼）/ 日志级别 `log_level`（缺省 info 不含敲的内容，debug 逐键记，热切换）/ 输入日志 `input_log`；
  `[shortcut]` 模式键 v / u、`question_mark`（缺省关，开了空缓冲区敲 `?` 进问字）、上屏第一 / 第二个译词的修饰键 `translation` / `translation_second`、删候选 `delete_candidate`（缺省 shift，用户词整删、词库词清学习）、翻译选中文字 `translate_selection`；
  历史 `[general] english_candidates` 与 `[apps] english_candidates_off` 在 macOS 上保留解析兼容，不参与 Shift「英」模式的路由，也不再显示偏好设置控件；
  `[dictionaries] domains` 打开随包的领域词库（`Resources/dicts/` 11 本，缺省只开 `idioms`），`disabled` 关掉用户目录 `dicts/` 里的某本导入词库；
  偏好设置「词库」页随包的可开关、导入的可开关 / 移除，可导入 TSV / Rime yaml / .qj。
- 中英模式是 `host/mode/mod.rs::ModeState` 自己的一份进程级状态（不再是 Caps Lock 硬件状态）：`[shortcut] switch_mode` 勾选的键单击一下翻一次，
  单击判定用 `qingjian-platform::key_tap::KeyTap`——它按**物理键位**记（`ModifierEvent { switch, slot, bare }`，macOS 左 / 右 Shift 是两个 slot，
  聚合的 `modifierFlags` 分不出左右），按下那一刻还要求**没搭着别的修饰键**（`bare`，`imk/modifiers.rs::bare_press` 判 ⌘⌥⌃ 与 Fn，Caps Lock 亮着不算），
  抬起时手上只剩这一个键位才命中；`FlagsChanged` 在 `imk/controller/mode.rs::handle_flags` 里经 `ModeState::modifier_flags` 喂给它，先比对 `KeyTap::is_held` 与聚合标志过滤重复的按下 / 抬起（重复抬起保留待定切换，重复按下不刷新时长），判定之后再用聚合标志 `resync` 对账
  （输入法可能在按住 Shift 时才被激活，漏掉抬起会留幽灵按下；对账必须在判定之后，否则抬起会被当成按下）。macOS 的 `ModeState` 从 `KeyTap::is_armed()` 读单击资格，用 `Instant` 记录按下时刻；抬起不超过 500 ms（含边界）才算短按，长按直接取消，不创建定时器。短按命中后再独立待定 150 ms：迟到的 KeyDown 若仍带原切换键标志就作废，否则在处理该 KeyDown 前确认；没有后续按键则定时确认。KeyDown 与其他修饰键事件会作废待定单击及其定时器；KeyDown 仍 `interrupt` 作废正按着的那次单击；输入源停用、配置变化、panic 善后会清理按下时间与待定单击，并注销定时器。定时回调核对定时器身份并用原客户端做组句收尾。共享 `KeyTap` 没有时长判定，Windows / Linux 的单击行为不变。
  Caps Lock 只管大小写，状态项靠现成的 0.25 s 轮询带 ⇪；共享配置默认值与新模板的 `[general] shift_letter` 均为 `"compose"`，旧配置缺项时也采用它，显式 `"passthrough"` 仍保留；
  这项配置也**只认真正按住 Shift 打出的大写**（`imk/controller/text.rs` 要 `Modifiers.shift`），
  Caps Lock 送来的大写仍旧直接交给应用、不进组句。
  英文模式始终纯直通，`ModeState::passthrough()` 只看 `english`。
  默认 info 日志记录控制器身份、激活时的应用标识、修饰键标志与中英状态、失活时的单击 / 定时器状态，以及每次激活后的首个 KeyDown 路由；启动日志带包版本。用于对照客户端重建会话与切换事件，不记录普通键码、字符或组句内容。
  `dispatch_event` 在应用识别、键码读取、提示清理及字符读取之前只读取 KeyDown 的修饰标志以消解待定单击，然后调用 `imk/controller/route/mod.rs::Route::key_down`；
  英文结果为 `Passthrough` 并立即返回 false，整个事件交还 macOS / 当前布局 / 应用。
  不调用 `insertText`、`note_passthrough`、`handle_text` 或 Engine，也不看 composition、英文候选配置、应用名单和翻译状态。
  已删除 `english_keyboard_text`、布局重解码与旧 ABC 解码测试；状态机及路由测试覆盖双向切换、组合键、候选配置解耦、组句收尾和中文标点。
  `handle_text` 只负责中文模式，保留中文模式的英文词识别；Windows / Linux 的英文候选实现不变。
  切模式时 `commit_raw` + `end_translation`（放弃待确认的译文）+ 停联想 + 收候选框，不留幽灵文本。
- macOS 升级时的一次性迁移：`Config::migrate_macos_pure_english` 在 `Settings::load` 读配置前跑，把老配置的 `[general] english_candidates` 改成 `false`
  （缺这一项的补上）。检查做完在配置同目录落一个 `.pure-english-migrated` 印记文件——印记记的是「这次检查过了」而不是「真的改了」，
  本来就已经是 `false` 的（新装的模板）也落。保留历史迁移兼容；现在即使配置又改为 `true`，macOS「英」也始终直通。**落盘顺序是硬约束**：读通 → 需要改时先改配置成功 →
  最后才落印记，中间任一步失败都不留印记，下次启动还能重试。
- 系统文本替换（系统设置「键盘 → 文本替换」）：`host/config/text_replacements.rs` 从 `NSUserDefaults` 全局域读 `NSUserDictionaryReplacementItems`
  （每条 `{ on, replace, with }`），激活输入法时重读，变了就经 Core `merge_replacements` 并进配置里的自定义短语再 `set_custom_phrases`；
  `[general] system_text_replacements` 开关（缺省开，「自定义短语」页勾选框），内容可能含证件号、地址，日志只记条数。
- 输入法进程由 launchd 拉起，看不到 shell 的环境变量：密钥写进配置同目录的 `.env`（`QINGJIAN_API_KEY=...`，输入法启动时 dotenvy 读入）或 `config.toml` 的 `api_key`。
- 本地整句模型：`bundle.sh` 把 `data/model/`（或 `QINGJIAN_MODEL_DIR`）三件套打进 `Resources/model/`，用户目录 `model/` 优先；`host/model/mod.rs` 在后台线程加载并预热（首次 Metal 编译）后
  `set_async_sentence_scorer` 接上，`refresh` 每键先读应用光标前 64 字给 Engine 当前文、查询后 `schedule_rescoring`，`RescoreMonitor` 停键 80 ms 请求、20 ms 轮询，
  结果到了重查一次只重画当前页（翻过页 / 动过高亮不动）；「云服务」页有开关（`[model] enabled`）。
- 端到端验证可用 `osascript` 的 System Events 往 TextEdit 发按键再读回文本（终端需要辅助功能权限；输入法得在中文模式）。

## apps/windows

一个产品两个 package：`server`（Server 进程：IPC 分派 + Engine + 命名管道 + 自绘候选窗与悬浮状态条）与 `tsf`（TSF 文本服务 DLL，lib 名固定 `qingjian_tsf`），
外加 `settings`（WinUI 3 设置程序，含「辅码」页）与 `installer`（Inno Setup）。
Server 侧辅码接线：`RouterConfig.aux_code_key` / `aux_code_show`（`apply_config` 热加载）、`assembly` 从随包 `codes/` 与用户 `codes/` 装码表
（`[aux_code] disabled` 过滤，`code_tables::load`）、按键在 `dispatch/key/input.rs` 分流（触发键进辅码态、辅码态里字母进码段、
大写（`shift_letter = "compose"`）先清码段回拼音态再进缓冲区、标点先上屏高亮候选再转全角）、候选窗 `ui/candidates/row.rs` 的 `Row.code` 把码用方括号括起来紧跟在候选词后面（不进 annotation），拼音行 `view.rs` 给码段加下划线。
热加载的 `dicts/` 与 `codes/` 目录与启动同款（修过一处传基础目录的错）。不合成一个 crate，因为 DLL 不能带 Engine 的依赖树，见 `apps/windows/README.md`；
协议类型在 `qingjian-platform::protocol`，设计见 `docs/design/architecture.md`「Windows：TSF」。
输入方案由 `[general] scheme` 一处决定，Server 启动与热加载各装配一次；形码的码表用 `dispatch::code::find_code_table` 找
（用户目录 `wubi/wubi86.tsv` 优先，随包 `assets/wubi/wubi86.tsv` 兜底——走 `assets/` 与 emoji / levels 一致，开发布局也对得上），**路径在启动时定下、热加载不重新找**。
选了形码却没有码表文件时只警告并按拼音跑——配置说五笔、引擎还在拼音是静默错位，宁可吵。
中英模式的两项设置（`[shortcut] switch_mode` 切换键：勾选 shift / control / ctrl+alt+space，`[general] english_mode` 内置英文模式开关）
由 Server 经协议下发给 DLL（`InputSettings`，见下文「按键行为设置」），改完在下一拍（约 320 ms）生效；
`ctrl+alt+space` 走 TSF 保留键登记（`com/key/preserved.rs` 的 `GUID_SWITCH_MODE`）。系统的 Ctrl + Space（「输入法/非输入法切换」）不进勾选项但适配它：
它翻的「输入法开 / 关」compartment（`com/mode/sink.rs`）关 = 英文、开 = 中文，我们切模式时把开关写成一致；开关一变也作废被截走 Space 的那次「单击 Ctrl」。
模式全局一份、存在 Server（`Router.english`），DLL 激活 / 得到焦点 / 轮询时 `SyncMode` 取回，用户切了 `ModeChanged` 报上去。会话号用线程 id（`com::session_id`）——TSF 的 client id
各进程都是同样那几个值，拿它当会话号会在 Server 那边撞号。四条切换入口都汇到
`service/mode.rs::set_english_mode` 一处拦住；状态条点击在 Server 侧（`dispatch/status/mod.rs`）按同一项拦，
设置界面在 `settings/src/panel/pages/general.rs`。

TSF 原有数字 / OEM 标点 / 空格键码按当前布局用 `ToUnicodeEx` 解析（bit 2 避免改变键盘状态），
仅接受单个非代理项 UTF-16 单元。字母、小键盘和 AltGr 处理不变，不保证组合音符输入。
拼音显示位置（`[general] preedit`）在 Windows 上分两处落地：Server 把它读进 `RouterConfig.preedit` 并随 `Frame.preedit_mode`
下发给 DLL，DLL（`com/service/key_sink.rs`）按 `inline()` 决定要不要放行内拼音，Server（`ui/candidates/render_data.rs::window_preedit`）
按 `in_window()` 决定候选窗口顶部画不画拼音行；`window` 模式没有组句范围，光标矩形改从 `com/edit/anchor.rs::caret_rect`（当前选区）量。
连不上 Server 时 DLL 自己拉起它（`tsf/src/com/service/launch.rs`）：`ShellExecuteW` 起与 DLL 同目录的 `qingjian-server.exe`
（`uiAccess=true` 的 exe 用 `CreateProcess` 报 740），进程内 5 秒冷却 + 跨进程命名互斥体防止砸出一串 Server；
起完清掉重连退避，下一键就试。Server 只在登录时由「启动」文件夹拉起，中途挂了以前只能等下次登录。

词库导入（设置「词库」页）走 `qingjian-dictionary::import` 转成 `.qj`（空词库拒绝），多选批量、成功的从 `[dictionaries] disabled` 摘掉、页面显示每个文件的结果；
Server 每次轮询比对用户 `dicts` 的路径 / mtime / 长度快照，配置没变也重载新增、同名更新与移除；配置解析失败时词库沿用上次有效的开关（#36）。

中英切换键（`[shortcut] switch_mode`）与内置英文模式开关（`[general] english_mode`）得在**按键到达之前**就知道
（单击判定在 `OnTestKeyUp`、是否登记语言栏按钮），但 DLL 跑在每个应用进程里、拿不到 Server 那份配置，
`%APPDATA%\Qingjian` 对 AppContainer 里的商店应用也读不到（那是给输入日志和 `.env` 用的目录，不该加 ACE）。
所以由 **Server 读配置、经协议下发**（`InputSettings`：`OpenSession` 回包带一次，之后每拍 `SyncMode` 跟着走），
DLL 不读文件、不查 mtime。`SessionOpened` 只回过协议版本对得上的 DLL——老的 `open` 是只写不读，
多回一条会被它当成下一次 `Poll` 的应答而报错，那条连接就废了；老 DLL 从 `ModeSync` 那一拍也能拿到同一份（新字段直接忽略）。

## assets

- `assets/sample/`：手写样例词库与释义表，不是产品数据。
- `assets/wubi/wubi86.tsv`：五笔码表（`dict-convert wubi` 生成，来源与许可见同目录 README，Apache-2.0）。
  `bundle.sh` 拷到 `Resources/wubi/`，Windows 安装器拷到 `{app}\assets\wubi\`（与两边 Server 的找法对齐：macOS `paths::code_table_path`、Windows `dispatch::code::find_code_table`）。
- `assets/emoji/emoji-zh.tsv` / `emoji-en.tsv`：Unicode CLDR 中文 / 英文 annotations 转出的 emoji 表（Unicode License v3，可发布；中文词与英文词各配 emoji，两张表加载时合成一张），
  `cargo run --release -p qingjian-dict-convert -- --out-dir assets/emoji emoji --language zh data/cldr/annotations-zh.json data/cldr/annotationsDerived-zh.json`（en 同理）。
- 英文词表词频：`uv run tools/corpus/english_frequency.py data/generated/english.tsv -o data/generated/english-frequency.tsv`，再 `... english <词表> --frequency <那个文件>`。

## tools/gloss-gen

用 LLM 批量生成释义表：`cargo run --release -p qingjian-gloss-gen -- generate`（密钥读 `QINGJIAN_API_KEY`，结果 JSONL 在 `data/generated/`，不进 git、可续跑，`--limit 80` 试跑）
再 `... export`（写 `glossary-{en,ja}.tsv`，产品数据在 `assets/glossary/`，见那里的 README；格式 `词\t词性. 译词[|假名]`）。CLI 与 bundle.sh 用的就是这两个文件。

## tools/dict-convert

产品数据的生成工具，输出到 `data/generated/`（gitignore）。
`qingjian-platform::extra_dictionaries` 另把 `assets/lexicon/fork_words.tsv` 编进各平台壳作为默认补充词库；它不依赖下载的上游产品数据包，当前收录“德元升”“代码审计”“很干扰”。

- `lexicon`：从 `assets/lexicon/`（自建词库源：规范字 + 常用词 + THUOCL 领域词）加 Unihan 读音（`data/unihan/Unihan_Readings.txt`）、LLM 多音字标注（`gloss-gen pinyin`，
  结果 `data/generated/pinyin-llm.jsonl`，不进 git）、语料词频（`lm-unigram.tsv`）建基础词库 `dict.tsv`（8.7 万条），并把 THUOCL 领域词按语料次数 < 50 拆成
  `dicts/<领域>.tsv` + `.qj`（11 本、13 万条，`--domain-keep-min`），流程见 `assets/lexicon/QINGJIAN.md`；`--extra-words` 并入人工挑的领域词 `assets/lexicon/domain_words.tsv`。
- `english`：转 `assets/lexicon/05_english/00_all_words.tsv`；同编码优先保留含大写的专名写法（Windows ≠ windows），
  展示写法补充表 `07_display_forms.tsv` 后置读入；`cedict`：释义表备用来源。中英混杂词源在 `assets/lexicon/mixed_words.tsv`（`lexicon --extra-words`）。
- `wubi`：Rime 形码码表（`.dict.yaml`，极点 86 五笔）→ `词\t编码\t词频`（`wubi.rs`，`--name` 决定文件名，缺省 `wubi86.tsv`）。
  **码表自带的权重不用**——那是码表顺序不是语料词频，用了同一个词在形码下和在拼音下会排得不一样；词频从青简词库按**词面**交叉回填，
  词库里没有的词给 `UNKNOWN_FREQUENCY = 1`。解析复用 `qingjian_dictionary::import::rime`（与用户导入 Rime 词库同一个解析器，
  形码码表的第二列是编码，格式一样）。词库还没收的词不收（码表整张进，不做取码推导，见 `docs/plan/wubi.md`）。
- `bigram`：统计语料；`--phrases` 给短语层、`--brand` 给品牌词（`assets/lexicon/brand.tsv`，青简 210）与中英混杂词（`mixed_words.tsv`，C盘 / B站：合成计数要成分词在语料里，C 不是 token，只能直接给一元，次数对着同音竞争词定），领域词也走合成计数（语料里只有几十次的词当 token 统计会吸走成分词的二元证据）。
- `mine`：从语料挖词库没收的高频词并过滤（`oov_filter.rs`：虚词规则 + 相邻字对 PMI≥3，`--candidates` 只重过滤）。
- `phrases`：挖短语层（两遍扫语料：相邻两词、两段二元都够频的相邻三词，总次数与对话语料次数都 ≥ 2000 + 边界规则，读音由成分词拼出；我的 / 不知道 / 有没有 这类常用词表不收的组合，
  `assets/lexicon/phrases.tsv`；词库已并入过短语时重跑加 `--refresh`）。
- `pack dict|lm|glossary|codes`：打 `.qj`（释义表也进容器；`codes` 是唯一带计算的一种，见下）。
- `stroke`：CNS11643 全字庫筆順（`data/cns/`，官方 Properties.zip / MapingTables.zip 解出，gitignore）+ 大陆序覆盖表
  `assets/stroke/prc-rules.tsv` → `data/generated/codes/stroke.tsv`（随包笔画表的源数据：7,991 字、127 KB，
  1 横 2 竖 3 撇 5 折 n 点捺；首笔按《通用规范汉字笔顺规范》GF 0023—2020 全对：门字头 / 戶→户 两条前缀规则 + 66 行整字覆盖，阝第二笔随规范改竖）；`--verify` 双对照——笔画数按一级字每 12 字取 1（291 字）、首笔按一级字 3,500 全量，白名单
  `assets/stroke/residual-whitelist.tsv`（7 字）与首笔 `assets/stroke/residual-first-strokes.tsv`（408 字，对照源几何假阳性；首笔不按几何近似放行，不符的字都要逐字进白名单）各自口径之外一处不符即退出码非 0；两张对照表（笔画数 / 首笔几何类别）由 `mmh-reference` 子命令从 hanzi-writer-data 生成到 `data/mmh/`（Arphic 许可，不进仓库、不随包；缺席时跳过对照并提示）。
  来源、许可与验收记录见 `assets/stroke/README.md`。
- `pack codes`：把 `codes/stroke.tsv` 与词库（缺省 `data/generated/dict.qj`）算成随包原生码表 `data/generated/codes/stroke.qj`
  （键位 1→h 横 / 2→s 竖 / 3→p 撇 / 5→z 折 / 点捺 n→n；单字「前 4 笔 + 末笔」，不足 5 笔按实际取；词组每字首笔，
  二字 2 码、三字 3 码、四字以上 = 前三字首笔 + 末字首笔；词里有一个字不在笔画表里整词跳过）；
  `--stroke` / `--dict` / `--output` 改路径，元数据缺省「笔画」/ `OFL-1.1` / CNS11643 数位发展部署名（可覆盖），数据版本取笔画表日期。
  2026-09-20 实测：词库 92,821 词条 / 91,904 词，有码 91,773、无码跳过 131，码表 91,773 条 / 3.0 MB。

## apps/linux

`qingjian-linux-server` 为独立产品 `0.1.0-dev`，装配本地 Engine、词库、释义、频率学习、个人 n-gram、词汇记录与可选输入日志，
本地整句模型（`data/model/model.qjm`，用户 `~/.local/share/qingjian/model/` 优先）按 `[model] enabled` 在后台加载、停键 80 ms 后重排，节拍与 Windows Server 的 `dispatch/rescore` 相同；不接云服务。`dispatch/session` 交换每个上下文的 EngineSession；真正的能力变化丢弃输入，普通焦点切换隔离保存。
默认面板插件仅转换事件，Shift 模式、候选点击、分页和失焦提交都由 Server 决定。

Unix socket 用共享长度前缀与 Frame（当前公共版本 7，与 `PROTOCOL_VERSION` 同步，Fcitx5 插件里写死在 `qingjian.cpp` 的 OpenSession）；插件复用一条连接，每个上下文独立会话。Linux v3 扩展逐会话握手、确认 Sensitive/Password/Disable 后接受按下/释放、焦点和点击事实。
候选回报绑定连接代次、上下文和服务端帧序号，仅当前聚焦页的有效释义进入 `note_displayed`，不把生成帧算作已展示。
`[general] preedit` 使用已有 `both` / `inline` / `window`；没有新增 Linux 自绘配置。详见 [linux-fcitx5.md](linux-fcitx5.md)。


## 当前分支的上游修复回移（2026-10-23）

来源与取舍见 [整合记录](upstream-integration-2026-10-23.md)。保持 0.1.8-dev 和现有 Core / IMK 架构。

- `dictionary/readings.rs` 在 TSV 与 mmap 词库加载后建立多音字总词频，`Match::reading_share` 提供读音占比，`.qj` 格式不变。
  词级排序和整句词图扣 `-ln(share)`；`SpanWord.reading` 独立于敲错 penalty，组合路径也扣同一代价，完整词保护不将少见读音误认成敲错。
- `FrequencyLearner` 保留原有 TSV 格式，最近使用日写入 sidecar；缺省半衰期 90 天，CLI 可用 `--tune decay-days=0` 关闭用于对照。
  输入串与读音分开记选择，`commit::Choice` 保存读音供撤销；整句也保留显式选择及撤销，不记整句词频。
  `unrecord_choice` 设置 dirty，确保保存后再撤销也能落盘。分段暂存仍在最终确认时才学习，并保留会话隔离。
- 异步模型的 Job / Scored 携带 serial，只有最新有效请求结果结束轮询；macOS 重查后再次调度缺分路径，保留翻页 / 高亮保护。
- macOS 定时监视用户词库的路径、mtime 与长度；设置窗口在点击别处、失焦、关闭时结束字段编辑，关闭仍保留 Accessory，候选显示仍做 unhide 恢复。
- postinstall 在登录用户缓存目录清理 IntlDataCache 后，仍按“等旧进程退出 → open -g → 注册”启动；测试身份由模板替换保持独立。
- Metal 创建前检查 residency set 支持，缺失时回退 CPU/F32；字体加载跳过无法栅格化的脚本文字轮廓，保留 emoji 位图并补宋体兜底。

2026-11-29 回移：设置写入标准表前保留行内表已有键；Windows TSF 诊断仅记键类别及长度，修饰键数字限制在本页；macOS 行内拼音使用显式属性样式，独显零宽占位与清空沿用原路径。

表达式子模式回移采用统一参数识别，保留 Engine 的组句缓存和负 Unix 时间戳取整。节气节日沿用快捷尾项位置。

模糊音新增 eng/ong 与自定义规则（`custom`、`custom_off`），规则集合由各壳按现有配置生命周期传入 Core。

未标注候选确认时补查本地译词，私密与自定义短语不写生词本。云端整句仅对词库可唯一确认读音的短句复用原有合成词次数与选择记录撤销机制。

26 键简拼纠错优先判断纯辅音串是否能经一处编辑得到完整读音，只有存在可比纠正时才计算原样整句分；未学过的两字母英文在全拼与中文简拼冲突时降低先验，个人有效偏好不变。

分段选词后剩余拼音的两端退格仍撤销最近选词，中间只编辑拼音；选择事务在最终确认前不学习。

日历候选前置作为默认关闭的 `[general] calendar_shortcuts_first`；macOS `[general] menubar_indicator` 默认开启，显式关闭时隐藏状态项，焦点变更的收起和轮询延续原流程。

macOS 长按退格通过 NSEvent 重复标志与控制器状态保护，组句删空后吞同次长按的重复事件；新按下、重新激活及英文直通重置保护。
