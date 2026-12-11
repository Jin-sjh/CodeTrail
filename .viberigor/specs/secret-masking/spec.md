# secret-masking Specification

## Purpose
读取文件内容时默认遮蔽疑似密钥的值，避免在界面上直接暴露，并防止遮蔽后的占位符被写回磁盘覆盖真实密钥。

## Requirements

### Requirement: 默认遮蔽
读取文件时系统 SHALL 默认把疑似密钥的值替换为固定标记 `•••[已遮蔽]•••`，保留键名与引号，并返回被遮蔽的处数。标记 MUST NOT 包含原值的任何字符。

#### Scenario: 配置文件中的密钥
- **WHEN** 读取含 `"apiKey": "abc123"` 的 JSON 配置文件
- **THEN** 返回内容里该值为遮蔽标记，键名保留，遮蔽处数为 1

#### Scenario: 无密钥的文件
- **WHEN** 读取不含疑似密钥的文件
- **THEN** 内容原样返回，遮蔽处数为 0

### Requirement: 识别规则
系统 SHALL 对配置类文件（扩展名 json、jsonc、toml、yaml、yml、ini、conf、cfg、properties、env，及以 `.env` 开头的文件名）按键名识别：键名最后一个片段属于 key（键名至少两个片段，如 api_key；单独的 key 不算）、token、secret、password、passwd、passphrase、credential、credentials、authorization、apikey 时遮蔽其值；对所有文件按值的形态识别：`sk-`、`ghp_` 等已知前缀令牌、`AKIA` 密钥标识、`Bearer` 令牌、三段式 JWT、私钥块（含 PGP 私钥块）、URL 里的密码（`scheme://user:password@host` 只遮蔽 password）；配置类文件中敏感键名后跟 YAML 块标量（`|`、`>`）时，遮蔽其下方缩进更深的值行。出现在其他字符串里的键值对不得破坏该字符串的引号。

#### Scenario: 不误伤相近键名
- **WHEN** 配置文件含 `"tokenCount": 5`、`"max_tokens": 4096`、`"keybindings": "x"`
- **THEN** 这些值不被遮蔽

#### Scenario: 单独的 key 不遮蔽
- **WHEN** 配置文件含 `"key": "ctrl+s"`
- **THEN** 不遮蔽

#### Scenario: 布尔与空值
- **WHEN** 敏感键名的值是 `true`、`null` 或空字符串
- **THEN** 不遮蔽

#### Scenario: 非配置文件只按形态识别
- **WHEN** 源码文件含 `const apiKey = process.env.X`
- **THEN** 不遮蔽

#### Scenario: URL 里的密码
- **WHEN** 任意文件含 `postgres://u:hunter2@h/db`
- **THEN** 只遮蔽 `hunter2`，协议、用户名和主机保留

#### Scenario: YAML 块标量
- **WHEN** YAML 文件含 `password: |`，密钥在下面缩进更深的行
- **THEN** 这些行被遮蔽，键名行与之后同级的键保留

#### Scenario: 字符串里的键值对不破坏引号
- **WHEN** JSON 值为 `"https://x?token=abc"`
- **THEN** `abc` 被遮蔽，右引号与后面的内容保留

#### Scenario: 已知形态令牌
- **WHEN** 任意文件含 `ghp_` 开头的 GitHub 令牌或 PEM 私钥块
- **THEN** 令牌或整个私钥块被遮蔽

### Requirement: 手动显示
读取命令 SHALL 接受“显示密钥”选项，选项开启时返回原文且遮蔽处数为 0。界面在有遮蔽时 SHALL 提示遮蔽处数并提供“显示密钥”按钮。

#### Scenario: 显示密钥
- **WHEN** 用户点“显示密钥”
- **THEN** 重新读取并显示原文

### Requirement: 遮蔽状态下禁止编辑
界面 SHALL 在有遮蔽且尚未显示密钥时禁用“编辑”，并提示先显示密钥；写入命令 MUST 拒绝包含遮蔽标记的内容。

#### Scenario: 遮蔽下不能编辑
- **WHEN** 文件被遮蔽后用户查看“编辑”按钮
- **THEN** 按钮不可用，并有提示

#### Scenario: 后端拒绝保存标记
- **WHEN** 调用写入命令且内容含遮蔽标记
- **THEN** 返回 `内容包含已遮蔽的占位符，无法保存`，文件不变
