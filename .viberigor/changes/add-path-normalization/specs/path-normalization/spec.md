# path-normalization Specification

## Purpose

让不同来源里指向同一个项目或同一个文件的路径写法（盘符与大小写、分隔符、尾部分隔符、`.` 与 `..`）归到同一个键，使项目归属、授权和文件轨迹不因写法不同而拆开。规范化只做词法处理，不访问文件系统，结果与当前目录和路径是否存在无关。

## ADDED Requirements

### Requirement: 规范化规则只有一处
系统 SHALL 用同一个规则规范化所有项目路径和文件路径：入库、项目归属、授权、手动指定和按路径的查询都 MUST 经过它，不得各自实现。规则 SHALL 统一分隔符为 `/`、合并连续分隔符、去掉 `.` 段和尾部分隔符（根与盘符根除外），并词法解析 `..`；盘符 SHALL 统一为大写。Unix 绝对路径（以单个 `/` 开头）里的反斜杠是文件名的一部分，MUST 原样保留，不换成 `/`。首尾空白只对盘符路径和 UNC 路径去掉；其他路径的首尾空白是名字的一部分，MUST 原样保留。空路径或只含空白的路径 MUST 得到“没有路径”，不得得到一个键。规则 MUST NOT 访问文件系统，也 MUST NOT 依赖当前目录。

#### Scenario: 分隔符与尾部分隔符
- **WHEN** 规范化 `C:\Work\Demo\` 与 `C:/Work//Demo`
- **THEN** 两者得到同一个规范形式 `C:/Work/Demo`

#### Scenario: 盘符大小写
- **WHEN** 规范化 `c:/work/demo` 与 `C:/work/demo`
- **THEN** 两者得到同一个规范形式，盘符为 `C`

#### Scenario: 空路径
- **WHEN** 规范化空字符串或只含空格的字符串
- **THEN** 结果为“没有路径”，不产生项目键

#### Scenario: Unix 路径里的反斜杠与首尾空白
- **WHEN** 规范化 `/x/a\b` 与 `/x/a/b`，以及 `/p/alpha ` 与 `/p/alpha`
- **THEN** 两组各自是两个不同的键；`C:\Work\Demo ` 去掉首尾空白后得到 `C:/Work/Demo`

#### Scenario: 相对路径保持相对
- **WHEN** 规范化 `src\a.rs`
- **THEN** 结果为 `src/a.rs`，不加上任何目录前缀

### Requirement: 比较键按路径形式决定大小写
系统 SHALL 对“盘符路径”或“UNC 路径”（形式判断，与运行平台无关）的键用全小写；其他路径的键 MUST 与规范形式相同，即大小写敏感。显示 SHALL 保留规范形式的大小写。UNC 路径 `\\server\share\x` SHALL 规范化为 `//server/share/x`，保留开头的两个斜杠。

#### Scenario: Windows 路径大小写不同
- **GIVEN** 一个来源记录项目路径 `C:\Work\Demo`，另一个来源记录 `c:/work/demo`
- **WHEN** 两者入库并按项目查询
- **THEN** 两个会话归到同一个项目，显示路径为 `C:/Work/Demo`（最早入库的那种写法）

#### Scenario: Unix 路径大小写不同
- **GIVEN** 两个会话的项目路径分别为 `/p/Alpha` 和 `/p/alpha`
- **WHEN** 按项目查询
- **THEN** 它们是两个项目

#### Scenario: 结果与运行平台无关
- **WHEN** 同一个库在 Windows 与 macOS 上以同样的参数查询
- **THEN** 两边得到同样的结果

### Requirement: 符号链接不参与规范化
系统 MUST NOT 解析符号链接。指向同一目录的两个路径是两个项目；这是已知限制。

#### Scenario: 符号链接指向同一目录
- **GIVEN** 一个目录 `/work/real`，另一个路径 `/work/link` 是指向它的符号链接
- **WHEN** 规范化两个路径
- **THEN** 结果为 `/work/real` 与 `/work/link`，是两个键

### Requirement: 规范化结果在入库时确定
系统 SHALL 在入库时计算并保存规范形式和键；查询参数用同样的规则计算。由于规则只依赖路径字符串，同一个原始路径在任何时候得到的键都相同。

#### Scenario: 迁移与新入库一致
- **GIVEN** 一个路径在迁移时被规范化，另一个相同的路径在之后入库
- **WHEN** 按项目查询
- **THEN** 两者得到同一个键
