# mcp-server Specification

## ADDED Requirements

### Requirement: 路径参数按规范化规则匹配
系统 SHALL 让所有接收路径参数的工具（`project_activity`、`file_history`、`read_session`、`search` 的项目过滤）的参数经过路径规范化后再与库比较；同一个文件或项目的不同写法 MUST 得到同一批结果。错误信息 MUST 与此前相同，不因规范化而泄露新信息。响应里显示的项目路径 SHALL 是规范形式。

#### Scenario: 同一文件的不同写法
- **GIVEN** 文件 `C:\Work\Demo\a.txt` 被已授权项目记录过写入
- **WHEN** 调用 `file_history`，文件参数写为 `c:/work/demo/a.txt`
- **THEN** 返回同一批写入记录

#### Scenario: 未授权与不存在的错误不变
- **WHEN** 调用带项目参数的工具，项目为未授权或不存在的写法
- **THEN** 返回与此前相同的“未授权”错误，错误里不含路径
