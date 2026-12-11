import { useState, useEffect, useRef, useCallback } from 'react'
import {
  FolderOpen,
  Database,
  FileText,
  Bot,
  ExternalLink,
  RefreshCw,
  CheckCircle,
  XCircle,
  ChevronDown,
  ChevronRight,
  File,
  Folder,
  ArrowLeft,
  MapPin,
  Settings,
  BookOpen,
  Lightbulb,
  MessageSquare,
  GitCommit,
  Zap,
  Activity,
  Save,
  X,
  Edit3,
  User,
  Search,
  Download,
  Eye,
  ShieldAlert,
} from 'lucide-react'
import type { ToolInfo, ProjectToolData, ProjectDataItem, FileInfo, FileContent, ActivityLog, ConversationMessage } from '../types'
import { invoke } from '../utils/tauri'

type ViewMode = 'overview' | 'activity' | 'project-detail' | 'file-browser' | 'file-content' | 'conversation-files' | 'log-detail'

export default function Tools() {
  const [tools, setTools] = useState<ToolInfo[]>([])
  const [projectData, setProjectData] = useState<ProjectToolData[]>([])
  const [loading, setLoading] = useState(true)
  const [expandedTool, setExpandedTool] = useState<string | null>(null)

  // 操作日志
  const [activityLogs, setActivityLogs] = useState<ActivityLog[]>([])
  const [filteredLogs, setFilteredLogs] = useState<ActivityLog[]>([])
  const [logsLoading, setLogsLoading] = useState(false)
  const [selectedLogTool, setSelectedLogTool] = useState<string | null>(null)
  const [expandedLogId, setExpandedLogId] = useState<string | null>(null)
  const [searchTerm, setSearchTerm] = useState('')

  // 文件浏览状态
  const [viewMode, setViewMode] = useState<ViewMode>('overview')
  const [currentProject, setCurrentProject] = useState<ProjectToolData | null>(null)
  const [currentFilePath, setCurrentFilePath] = useState<string | null>(null)
  const [fileContent, setFileContent] = useState<string | null>(null)
  const [originalContent, setOriginalContent] = useState<string | null>(null)
  const [isEditing, setIsEditing] = useState(false)
  const [saving, setSaving] = useState(false)
  // 被遮蔽的疑似密钥处数；大于 0 时禁止编辑，避免把遮蔽标记写回磁盘
  const [maskedCount, setMaskedCount] = useState(0)
  const [confirmingSave, setConfirmingSave] = useState(false)
  const [dirFiles, setDirFiles] = useState<FileInfo[]>([])
  const [dirLoading, setDirLoading] = useState(false)
  const [dirPath, setDirPath] = useState<string | null>(null)
  const [currentConversation, setCurrentConversation] = useState<string | null>(null)
  const [conversationMessages, setConversationMessages] = useState<ConversationMessage[]>([])
  const [convLoading, setConvLoading] = useState(false)
  const [convError, setConvError] = useState<string | null>(null)

  const editorRef = useRef<HTMLTextAreaElement>(null)

  const hasUnsavedChanges = fileContent !== originalContent

  // 导出功能
  const exportLogs = async (format: 'json' | 'csv') => {
    if (activityLogs.length === 0) {
      alert('没有可导出的数据')
      return
    }

    try {
      let content: string
      let filename: string
      let mimeType: string

      if (format === 'json') {
        content = JSON.stringify(activityLogs, null, 2)
        filename = `codetrail_logs_${new Date().toISOString().slice(0, 10)}.json`
        mimeType = 'application/json'
      } else {
        // CSV format - 正确处理特殊字符
        const escapeCsv = (field: string): string => {
          if (field == null) return '""'
          const str = String(field)
          // 如果包含逗号、双引号、换行符，用双引号包裹，内部双引号转义为两个双引号
          if (str.includes('"') || str.includes(',') || str.includes('\n') || str.includes('\r')) {
            return '"' + str.replace(/"/g, '""') + '"'
          }
          return '"' + str + '"'
        }
        const headers = ['id', 'tool', 'log_type', 'title', 'detail', 'model', 'project_path', 'file_path', 'timestamp']
        const csvRows = [
          headers.map(escapeCsv).join(','),
          ...activityLogs.map(log => [
            log.id,
            log.tool,
            log.log_type,
            log.title || '',
            log.detail || '',
            log.model || '',
            log.project_path || '',
            log.file_path || '',
            log.timestamp
          ].map(v => escapeCsv(String(v))).join(','))
        ]
        content = csvRows.join('\r\n')
        filename = `codetrail_logs_${new Date().toISOString().slice(0, 10)}.csv`
        mimeType = 'text/csv'
      }

      // 使用浏览器下载 API (在 Tauri 中也能工作)
      const blob = new Blob([content], { type: mimeType })
      const url = URL.createObjectURL(blob)
      const a = document.createElement('a')
      a.href = url
      a.download = filename
      document.body.appendChild(a)
      a.click()
      document.body.removeChild(a)
      URL.revokeObjectURL(url)
      
      alert(`导出成功！文件已下载: ${filename}`)
    } catch (e) {
      console.error('导出失败:', e)
      alert(`导出失败: ${e}`)
    }
  }

  // 检测文件语言类型
  const getLanguageFromPath = (path: string): string => {
    const ext = path.split('.').pop()?.toLowerCase() || ''
    const langMap: Record<string, string> = {
      'js': 'javascript',
      'jsx': 'javascript',
      'ts': 'typescript',
      'tsx': 'typescript',
      'py': 'python',
      'rs': 'rust',
      'go': 'go',
      'java': 'java',
      'c': 'c',
      'cpp': 'cpp',
      'h': 'c',
      'hpp': 'cpp',
      'css': 'css',
      'scss': 'scss',
      'html': 'html',
      'xml': 'xml',
      'json': 'json',
      'md': 'markdown',
      'sql': 'sql',
      'sh': 'bash',
      'bash': 'bash',
      'yml': 'yaml',
      'yaml': 'yaml',
      'toml': 'toml',
    }
    return langMap[ext] || 'text'
  }

  // 简单语法高亮（基础版本）
  const highlightCode = (code: string, language: string): string => {
    // 转义 HTML
    const escapeHtml = (str: string): string => {
      return str
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;')
        .replace(/'/g, '&#039;')
    }
    
    let highlighted = escapeHtml(code)
    
    // 基础语法高亮规则
    if (['javascript', 'typescript', 'jsx', 'tsx'].includes(language)) {
      // 关键字
      highlighted = highlighted.replace(/\b(const|let|var|function|return|if|else|for|while|do|switch|case|break|continue|new|this|class|extends|import|export|from|async|await|try|catch|finally|throw|typeof|instanceof|in|of|null|undefined|true|false)\b/g, '<span class="text-purple-400">$1</span>')
      // 字符串
      highlighted = highlighted.replace(/(["'])(?:(?=(\\?))\2.)*?\1/g, '<span class="text-emerald-400">$&</span>')
      // 注释
      highlighted = highlighted.replace(/\/\/.*$/gm, '<span class="text-dark-500">$&</span>')
      // 数字
      highlighted = highlighted.replace(/\b(\d+\.?\d*)\b/g, '<span class="text-amber-400">$1</span>')
    } else if (language === 'python') {
      // Python 关键字
      highlighted = highlighted.replace(/\b(def|class|return|if|elif|else|for|while|import|from|as|try|except|finally|with|lambda|pass|break|continue|True|False|None|and|or|not|in|is)\b/g, '<span class="text-purple-400">$1</span>')
      // 字符串
      highlighted = highlighted.replace(/(["'])(?:(?=(\\?))\2.)*?\1/g, '<span class="text-emerald-400">$&</span>')
      // 注释
      highlighted = highlighted.replace(/#.*$/gm, '<span class="text-dark-500">$&</span>')
    } else if (language === 'rust') {
      // Rust 关键字
      highlighted = highlighted.replace(/\b(let|mut|fn|return|if|else|for|while|loop|match|pub|struct|enum|impl|trait|use|mod|const|static|self|Super|super|crate|where|async|await|move|ref)\b/g, '<span class="text-purple-400">$1</span>')
      // 字符串
      highlighted = highlighted.replace(/(["'])(?:(?=(\\?))\2.)*?\1/g, '<span class="text-emerald-400">$&</span>')
      // 注释
      highlighted = highlighted.replace(/\/\/.*$/gm, '<span class="text-dark-500">$&</span>')
      highlighted = highlighted.replace(/\/\*[\s\S]*?\*\//g, '<span class="text-dark-500">$&</span>')
    }
    
    return highlighted
  }

  const load = async () => {
    setLoading(true)
    try {
      const [toolsRes, projectRes] = await Promise.all([
        invoke('get_tools_status') as Promise<ToolInfo[]>,
        invoke('scan_project_data') as Promise<ProjectToolData[]>,
      ])
      setTools(toolsRes)
      setProjectData(projectRes)
    } catch (e) {
      console.error(e)
    }
    setLoading(false)
  }

  const loadActivityLogs = async (toolName: string) => {
    setLogsLoading(true)
    setSelectedLogTool(toolName)
    setSearchTerm('') // 重置搜索
    try {
      const logs = await invoke('get_activity_logs', { toolName, limit: 200 }) as ActivityLog[]
      setActivityLogs(logs)
      setFilteredLogs(logs)
    } catch (e) {
      const msg = typeof e === 'string' ? e : String(e)
      console.error(e)
      alert(`加载操作日志失败：${msg}`)
      setActivityLogs([])
      setFilteredLogs([])
    }
    setLogsLoading(false)
  }

  // 搜索过滤
  useEffect(() => {
    if (!searchTerm.trim()) {
      setFilteredLogs(activityLogs)
      return
    }
    const term = searchTerm.toLowerCase()
    const filtered = activityLogs.filter(log => 
      log.title.toLowerCase().includes(term) ||
      (log.detail && log.detail.toLowerCase().includes(term)) ||
      log.log_type.toLowerCase().includes(term) ||
      (log.model && log.model.toLowerCase().includes(term)) ||
      (log.project_path && log.project_path.toLowerCase().includes(term)) ||
      (log.file_path && log.file_path.toLowerCase().includes(term))
    )
    setFilteredLogs(filtered)
  }, [searchTerm, activityLogs])

  useEffect(() => { load() }, [])

  const handleOpenPath = async (path: string) => {
    try { await invoke('open_path', { path }) } catch (e) { console.error(e) }
  }

  const handleBrowseDir = async (path: string) => {
    setDirPath(path)
    setDirLoading(true)
    try {
      const result = await invoke('list_dir_contents', { path }) as FileInfo[]
      setDirFiles(result.sort((a, b) => {
        if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1
        return a.name.localeCompare(b.name)
      }))
      setViewMode('file-browser')
    } catch (e) {
      const msg = typeof e === 'string' ? e : String(e)
      console.error(e)
      alert(`无法读取目录：${msg}`)
      setDirFiles([])
    }
    setDirLoading(false)
  }

  const handleViewFile = async (path: string, reveal = false) => {
    setCurrentFilePath(path)
    setFileContent(null)
    setOriginalContent(null)
    setIsEditing(false)
    setMaskedCount(0)
    try {
      const result = await invoke('read_file_content', { path, reveal }) as FileContent
      setFileContent(result.content)
      setOriginalContent(result.content)
      setMaskedCount(result.masked_count)
      setViewMode('file-content')
    } catch (e) {
      const msg = typeof e === 'string' ? e : String(e)
      console.error(e)
      alert(`无法读取文件：${msg}`)
      setFileContent('无法读取文件内容')
      setOriginalContent(null)
      setViewMode('file-content')
    }
  }

  const handleSaveFile = useCallback(async () => {
    if (!currentFilePath || fileContent === null) return
    setSaving(true)
    try {
      await invoke('save_file_content', { path: currentFilePath, content: fileContent })
      setOriginalContent(fileContent)
      setIsEditing(false)
    } catch (e) {
      const msg = typeof e === 'string' ? e : String(e)
      console.error('保存失败', e)
      alert(`保存失败：${msg}`)
    }
    setSaving(false)
  }, [currentFilePath, fileContent])

  // 保存前的二次确认：按钮与 Ctrl/Cmd+S 都走这里，确认后才调用 handleSaveFile
  const requestSave = useCallback(() => {
    if (!currentFilePath || fileContent === null) return
    setConfirmingSave(true)
  }, [currentFilePath, fileContent])

  const confirmSave = () => {
    setConfirmingSave(false)
    handleSaveFile()
  }

  // 键盘快捷键。必须放在 handleSaveFile、requestSave 之后并把它列入依赖：
  // 它们读取最新的 fileContent，监听器不重新注册就会保存过期内容（I-001）
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      // Cmd+S 或 Ctrl+S 保存
      if (e.key === 'Escape' && confirmingSave) {
        setConfirmingSave(false)
        return
      }
      if ((e.metaKey || e.ctrlKey) && e.key === 's') {
        e.preventDefault()
        if (isEditing && hasUnsavedChanges && currentFilePath) {
          requestSave()
        } else if (!isEditing) {
          // 如果不在编辑模式，显示提示
          alert('请先点击"编辑"按钮进入编辑模式')
        }
      }
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [isEditing, hasUnsavedChanges, currentFilePath, requestSave, confirmingSave])

  const handleDiscardEdit = () => {
    if (originalContent !== null) {
      setFileContent(originalContent)
    }
    setIsEditing(false)
  }

  const handleItemClick = (item: ProjectDataItem) => {
    if (item.name.endsWith('/')) {
      handleBrowseDir(item.path)
    } else {
      handleViewFile(item.path)
    }
  }

  const handleViewConversation = async (conversationId: string) => {
    setCurrentConversation(conversationId)
    setConvLoading(true)
    setConversationMessages([])
    setConvError(null)
    try {
      const msgs = await invoke('get_cursor_conversation_detail', { conversationId }) as ConversationMessage[]
      setConversationMessages(msgs)
      setViewMode('conversation-files')
    } catch (e) {
      console.error('加载对话详情失败:', e)
      const errorMsg = typeof e === 'string' ? e : '加载对话详情时发生未知错误'
      setConvError(errorMsg)
      // 显示错误提示
      alert(errorMsg)
    }
    setConvLoading(false)
  }

  // 点击操作日志条目 - 根据类型跳转
  const handleLogClick = (log: ActivityLog) => {
    // 有 file_path 的，打开文件编辑
    if (log.file_path) {
      handleViewFile(log.file_path)
      return
    }
    // ai_code 类型，查看对话文件
    if (log.log_type === 'ai_code') {
      handleViewConversation(log.id)
      return
    }
    // 其他类型，展开详情面板
    setExpandedLogId(expandedLogId === log.id ? null : log.id)
  }

  // 判断日志是否可点击
  const isLogClickable = (log: ActivityLog) => {
    return !!log.file_path || log.log_type === 'ai_code' || !!log.detail || !!log.extra
  }

  const formatSize = (bytes: number) => {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`
  }

  const formatDate = (ts: number) => {
    if (!ts) return '-'
    return new Date(ts * 1000).toLocaleString('zh-CN', {
      month: '2-digit', day: '2-digit',
      hour: '2-digit', minute: '2-digit',
    })
  }

  const formatDateFull = (ts: number) => {
    if (!ts) return '-'
    return new Date(ts * 1000).toLocaleString('zh-CN', {
      year: 'numeric', month: '2-digit', day: '2-digit',
      hour: '2-digit', minute: '2-digit', second: '2-digit',
    })
  }

  const getItemIcon = (itemType: string) => {
    switch (itemType) {
      case 'config': return <Settings size={14} className="text-blue-400" />
      case 'plan': return <Lightbulb size={14} className="text-amber-400" />
      case 'rules': return <BookOpen size={14} className="text-purple-400" />
      case 'memory': return <Database size={14} className="text-emerald-400" />
      case 'session': return <MessageSquare size={14} className="text-cyan-400" />
      case 'claude_md': return <FileText size={14} className="text-orange-400" />
      default: return <File size={14} className="text-dark-500" />
    }
  }

  const getItemLabel = (itemType: string) => {
    switch (itemType) {
      case 'config': return '配置'
      case 'plan': return '计划'
      case 'rules': return '规则'
      case 'memory': return '记忆'
      case 'session': return '会话'
      case 'claude_md': return '指令'
      default: return '其他'
    }
  }

  const getItemLabelColor = (itemType: string) => {
    switch (itemType) {
      case 'config': return 'text-blue-400 bg-blue-500/10'
      case 'plan': return 'text-amber-400 bg-amber-500/10'
      case 'rules': return 'text-purple-400 bg-purple-500/10'
      case 'memory': return 'text-emerald-400 bg-emerald-500/10'
      case 'session': return 'text-cyan-400 bg-cyan-500/10'
      case 'claude_md': return 'text-orange-400 bg-orange-500/10'
      default: return 'text-dark-400 bg-dark-800'
    }
  }

  const getLogIcon = (logType: string) => {
    switch (logType) {
      case 'ai_code': return <Zap size={14} className="text-blue-400" />
      case 'commit': return <GitCommit size={14} className="text-emerald-400" />
      case 'conversation': return <MessageSquare size={14} className="text-cyan-400" />
      case 'memory': return <Database size={14} className="text-purple-400" />
      case 'automation': return <Zap size={14} className="text-amber-400" />
      case 'automation_run': return <Activity size={14} className="text-green-400" />
      case 'claude_md': return <FileText size={14} className="text-orange-400" />
      case 'config': return <Settings size={14} className="text-blue-400" />
      case 'plan': return <Lightbulb size={14} className="text-amber-400" />
      case 'file_change': return <File size={14} className="text-dark-400" />
      default: return <File size={14} className="text-dark-500" />
    }
  }

  const getLogLabel = (logType: string) => {
    switch (logType) {
      case 'ai_code': return 'AI编码'
      case 'commit': return '提交'
      case 'conversation': return '对话'
      case 'memory': return '记忆'
      case 'automation': return '自动化'
      case 'automation_run': return '运行'
      case 'claude_md': return '指令'
      case 'config': return '配置'
      case 'plan': return '计划'
      case 'file_change': return '文件'
      default: return logType
    }
  }

  const getLogLabelColor = (logType: string) => {
    switch (logType) {
      case 'ai_code': return 'text-blue-400 bg-blue-500/10'
      case 'commit': return 'text-emerald-400 bg-emerald-500/10'
      case 'conversation': return 'text-cyan-400 bg-cyan-500/10'
      case 'memory': return 'text-purple-400 bg-purple-500/10'
      case 'automation': return 'text-amber-400 bg-amber-500/10'
      case 'automation_run': return 'text-green-400 bg-green-500/10'
      case 'claude_md': return 'text-orange-400 bg-orange-500/10'
      case 'config': return 'text-blue-400 bg-blue-500/10'
      case 'plan': return 'text-amber-400 bg-amber-500/10'
      case 'file_change': return 'text-dark-400 bg-dark-800'
      default: return 'text-dark-400 bg-dark-800'
    }
  }

  const toolMeta: Record<string, { desc: string; color: string; globalPaths: { path: string; label: string }[] }> = {
    'Cursor': {
      desc: 'AI 代码编辑器，基于 VS Code',
      color: 'blue',
      globalPaths: [
        { path: '~/.cursor/', label: '全局配置' },
        { path: '~/Library/Application Support/Cursor/', label: '应用数据' },
      ],
    },
    'CodeBuddy': {
      desc: '腾讯 AI 编程助手',
      color: 'purple',
      globalPaths: [
        { path: '~/.codebuddy/', label: '全局配置' },
        { path: '~/Library/Application Support/CodeBuddy CN/', label: '应用数据' },
      ],
    },
    'Claude Code': {
      desc: 'Anthropic Claude CLI 工具',
      color: 'amber',
      globalPaths: [
        { path: '~/.claude/', label: '全局配置' },
      ],
    },
  }

  // ── 文件内容视图（可编辑） ──
  if (viewMode === 'file-content' && currentFilePath) {
    return (
      <div className="p-8 max-w-5xl mx-auto animate-fade-in">
        <div className="flex items-center justify-between mb-4">
          <div className="flex items-center gap-3">
            <button
              onClick={() => {
                if (isEditing && hasUnsavedChanges) {
                  if (!confirm('有未保存的更改，确定返回？')) return
                }
                if (dirPath) setViewMode('file-browser')
                else if (currentProject) setViewMode('project-detail')
                else setViewMode('overview')
                setCurrentFilePath(null)
                setFileContent(null)
                setOriginalContent(null)
                setIsEditing(false)
                setMaskedCount(0)
                setConfirmingSave(false)
              }}
              className="p-1.5 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 hover:text-dark-100 transition-colors"
            >
              <ArrowLeft size={16} />
            </button>
            <FileText size={16} className="text-dark-400" />
            <span className="text-sm text-dark-200 font-mono truncate max-w-md">{currentFilePath.split('/').pop()}</span>
            {hasUnsavedChanges && (
              <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-amber-500/10 text-amber-400">未保存</span>
            )}
          </div>
          <div className="flex items-center gap-2">
            {isEditing ? (
              <>
                <button
                  onClick={handleDiscardEdit}
                  className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors"
                >
                  <X size={12} /> 取消
                </button>
                <button
                  onClick={requestSave}
                  disabled={saving || !hasUnsavedChanges}
                  className="flex items-center gap-1.5 px-3 py-1.5 bg-blue-600 hover:bg-blue-700 disabled:opacity-50 text-white text-xs rounded-lg transition-colors"
                >
                  <Save size={12} /> {saving ? '保存中...' : '保存'}
                </button>
              </>
            ) : (
              <>
                <button onClick={() => handleOpenPath(currentFilePath)}
                  className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors">
                  <ExternalLink size={12} /> 在编辑器中打开
                </button>
                <button
                  onClick={() => setIsEditing(true)}
                  disabled={maskedCount > 0}
                  title={maskedCount > 0 ? '内容含已遮蔽的密钥，先点“显示密钥”才能编辑' : undefined}
                  className="flex items-center gap-1.5 px-3 py-1.5 bg-blue-600 hover:bg-blue-700 disabled:opacity-50 disabled:cursor-not-allowed disabled:hover:bg-blue-600 text-white text-xs rounded-lg transition-colors"
                >
                  <Edit3 size={12} /> 编辑
                </button>
              </>
            )}
          </div>
        </div>
        {maskedCount > 0 && !isEditing && (
          <div className="mb-3 flex items-center justify-between gap-3 px-4 py-2.5 rounded-xl border border-amber-500/20 bg-amber-500/5">
            <div className="flex items-center gap-2 text-xs text-amber-300">
              <ShieldAlert size={14} />
              <span>已遮蔽 {maskedCount} 处疑似密钥。要编辑请先点“显示密钥”。</span>
            </div>
            <button
              onClick={() => handleViewFile(currentFilePath, true)}
              className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-200 text-xs rounded-lg transition-colors"
            >
              <Eye size={12} /> 显示密钥
            </button>
          </div>
        )}
        {confirmingSave && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60">
            <div
              role="dialog"
              aria-modal="true"
              aria-labelledby="confirm-save-title"
              className="w-full max-w-lg mx-4 p-5 rounded-xl border border-dark-700 bg-dark-900 shadow-xl"
            >
              <h3 id="confirm-save-title" className="text-sm font-medium text-dark-100 mb-2">确认写入文件</h3>
              <p className="text-xs text-dark-400 mb-1">将写入：</p>
              <code className="block text-xs text-dark-200 font-mono break-all px-3 py-2 mb-4 rounded-lg bg-dark-800">{currentFilePath}</code>
              <div className="flex justify-end gap-2">
                <button
                  onClick={() => setConfirmingSave(false)}
                  className="px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors"
                >
                  取消
                </button>
                <button
                  autoFocus
                  onClick={confirmSave}
                  className="px-3 py-1.5 bg-blue-600 hover:bg-blue-700 text-white text-xs rounded-lg transition-colors"
                >
                  确认保存
                </button>
              </div>
            </div>
          </div>
        )}
        <div className="bg-dark-900 border border-dark-800 rounded-xl overflow-hidden">
          <div className="px-4 py-2 border-b border-dark-800 bg-dark-900/50 flex items-center justify-between">
            <code className="text-[10px] text-dark-500 font-mono truncate">{currentFilePath}</code>
            <span className="text-[10px] text-dark-600">{isEditing ? '编辑模式' : '只读模式'}</span>
          </div>
          {isEditing ? (
            <textarea
              ref={editorRef}
              value={fileContent || ''}
              onChange={(e) => setFileContent(e.target.value)}
              className="w-full p-4 text-xs text-dark-300 font-mono bg-transparent resize-none outline-none overflow-auto max-h-[70vh] whitespace-pre break-words leading-relaxed focus:ring-0"
              style={{ minHeight: '400px' }}
              spellCheck={false}
            />
          ) : (
            <div className="overflow-x-auto max-h-[70vh]">
              {currentFilePath && (
                <div className="px-4 py-1 border-b border-dark-800 bg-dark-900/30">
                  <span className="text-[10px] text-dark-600">{getLanguageFromPath(currentFilePath)}</span>
                </div>
              )}
              <pre 
                className="p-4 text-xs font-mono overflow-x-auto max-h-[70vh] whitespace-pre break-words leading-relaxed"
                dangerouslySetInnerHTML={{ 
                  __html: currentFilePath 
                    ? highlightCode(fileContent || '加载中...', getLanguageFromPath(currentFilePath))
                    : (fileContent || '加载中...')
                }}
              />
            </div>
          )}
        </div>
      </div>
    )
  }

  // ── 目录浏览视图 ──
  if (viewMode === 'file-browser' && dirPath) {
    return (
      <div className="p-8 max-w-4xl mx-auto animate-fade-in">
        <div className="flex items-center justify-between mb-6">
          <div className="flex items-center gap-3">
            <button
              onClick={() => {
                setViewMode(currentProject ? 'project-detail' : 'overview')
                setDirPath(null)
                setDirFiles([])
              }}
              className="p-1.5 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 hover:text-dark-100 transition-colors"
            >
              <ArrowLeft size={16} />
            </button>
            <Folder size={16} className="text-blue-400" />
            <div>
              <h2 className="text-lg font-bold text-dark-50">{dirPath.split('/').pop()}</h2>
              <p className="text-dark-500 text-xs font-mono">{dirPath}</p>
            </div>
          </div>
          <div className="flex gap-2">
            <button onClick={() => handleOpenPath(dirPath)} className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors">
              <ExternalLink size={12} /> 在 Finder 中打开
            </button>
            <button onClick={() => handleBrowseDir(dirPath)} className="p-1.5 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 transition-colors">
              <RefreshCw size={14} />
            </button>
          </div>
        </div>
        {dirLoading ? (
          <div className="flex items-center justify-center py-20 text-dark-500"><RefreshCw size={18} className="animate-spin mr-2" />加载中...</div>
        ) : dirFiles.length === 0 ? (
          <div className="text-center py-20 text-dark-500"><FolderOpen size={32} className="mx-auto mb-3 opacity-30" /><p>目录为空或不存在</p></div>
        ) : (
          <div className="bg-dark-900 border border-dark-800 rounded-xl overflow-hidden">
            <div className="px-4 py-2 border-b border-dark-800 bg-dark-900/50">
              <span className="text-xs text-dark-500">{dirFiles.length} 个项目</span>
            </div>
            <div className="divide-y divide-dark-800">
              {dirFiles.map(file => (
                <button key={file.path} onClick={() => file.is_dir ? handleBrowseDir(file.path) : handleViewFile(file.path)}
                  className="w-full flex items-center gap-3 px-4 py-2.5 hover:bg-dark-800/50 transition-colors text-left group">
                  {file.is_dir ? <Folder size={16} className="text-blue-400 shrink-0" /> : <File size={16} className="text-dark-500 shrink-0" />}
                  <span className="flex-1 text-sm text-dark-200 group-hover:text-blue-400 transition-colors truncate">{file.name}</span>
                  <span className="text-[10px] text-dark-600 shrink-0">{formatSize(file.size)}</span>
                  <span className="text-[10px] text-dark-600 shrink-0">{formatDate(file.modified)}</span>
                  <ChevronRight size={12} className="text-dark-600 group-hover:text-blue-400 transition-colors shrink-0" />
                </button>
              ))}
            </div>
          </div>
        )}
      </div>
    )
  }

  // ── 对话详情视图 ──
  if (viewMode === 'conversation-files' && currentConversation) {
    return (
      <div className="p-8 max-w-4xl mx-auto animate-fade-in">
        <div className="flex items-center gap-3 mb-6">
          <button onClick={() => { 
            setViewMode('activity'); 
            setCurrentConversation(null); 
            setConversationMessages([]);
            setConvError(null);
          }}
            className="p-1.5 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 hover:text-dark-100 transition-colors">
            <ArrowLeft size={16} />
          </button>
          <Zap size={16} className="text-blue-400" />
          <div>
            <h2 className="text-lg font-bold text-dark-50">对话详情</h2>
            <p className="text-dark-500 text-xs font-mono">ID: {currentConversation.slice(0, 8)}...</p>
          </div>
        </div>

        {convLoading ? (
          <div className="flex items-center justify-center py-20 text-dark-500">
            <RefreshCw size={18} className="animate-spin mr-2" />加载对话内容...
          </div>
        ) : convError ? (
          <div className="bg-red-500/10 border border-red-500/30 rounded-xl p-6 animate-fade-in">
            <div className="flex items-start gap-3">
              <XCircle size={20} className="text-red-400 shrink-0 mt-0.5" />
              <div>
                <h3 className="text-sm font-bold text-red-400 mb-2">加载对话详情失败</h3>
                <p className="text-xs text-dark-300 whitespace-pre-wrap leading-relaxed">{convError}</p>
                <button
                  onClick={() => { setConvError(null); setViewMode('activity') }}
                  className="mt-4 px-3 py-1.5 bg-red-500/20 hover:bg-red-500/30 text-red-400 text-xs rounded-lg transition-colors"
                >
                  返回操作日志
                </button>
              </div>
            </div>
          </div>
        ) : conversationMessages.length === 0 ? (
          <div className="text-center py-20 text-dark-500">
            <MessageSquare size={32} className="mx-auto mb-3 opacity-30" />
            <p>未找到对话内容</p>
            <p className="text-xs mt-1">该对话可能已被清除或数据不可用</p>
          </div>
        ) : (
          <div className="space-y-3">
            {conversationMessages.map((msg, i) => {
              const isUser = msg.msg_type === 1
              return (
                <div key={i} className={`
                  rounded-xl border overflow-hidden
                  ${isUser ? 'bg-dark-900 border-dark-800' : 'bg-dark-950 border-blue-500/20'}
                `}>
                  {/* 消息头 */}
                  <div className="flex items-center gap-2 px-4 py-2 border-b border-dark-800/50">
                    {isUser ? (
                      <User size={14} className="text-dark-400" />
                    ) : (
                      <Bot size={14} className="text-blue-400" />
                    )}
                    <span className="text-xs font-medium text-dark-400">
                      {isUser ? '用户' : 'AI'}
                    </span>
                    {msg.model && (
                      <span className="text-[10px] px-1.5 py-0.5 rounded-full text-blue-400 bg-blue-500/10">
                        {msg.model}
                      </span>
                    )}
                    {msg.is_agentic && (
                      <span className="text-[10px] px-1.5 py-0.5 rounded-full text-amber-400 bg-amber-500/10">
                        Agent
                      </span>
                    )}
                  </div>
                  {/* 消息内容 */}
                  <div className="px-4 py-3">
                    {msg.text && (
                      <p className="text-sm text-dark-200 whitespace-pre-wrap leading-relaxed">{msg.text}</p>
                    )}
                    {/* 关联文件 */}
                    {msg.file_paths.length > 0 && (
                      <div className="mt-3 space-y-1">
                        <p className="text-[10px] text-dark-600 uppercase tracking-wider font-bold">
                          涉及文件 ({msg.file_paths.length})
                        </p>
                        {msg.file_paths.map((fp, fi) => {
                          const fileName = fp.split('/').pop() || fp
                          const exists = fp.startsWith('/')
                          return (
                            <button key={fi}
                              onClick={() => exists ? handleViewFile(fp) : undefined}
                              className={`
                                w-full flex items-center gap-2 px-2 py-1.5 rounded-lg text-left transition-colors
                                ${exists ? 'hover:bg-dark-800/50 cursor-pointer group' : 'opacity-50'}
                              `}
                            >
                              <File size={12} className="text-dark-500 group-hover:text-blue-400 transition-colors shrink-0" />
                              <span className="text-xs text-dark-300 group-hover:text-blue-400 transition-colors truncate flex-1 font-mono">
                                {fileName}
                              </span>
                              <span className="text-[10px] text-dark-600 font-mono truncate max-w-[200px]">
                                {fp.replace(/^\/Users\/[^/]+/, '~')}
                              </span>
                              {exists && <Edit3 size={10} className="text-dark-600 group-hover:text-blue-400 transition-colors shrink-0" />}
                            </button>
                          )
                        })}
                      </div>
                    )}
                  </div>
                </div>
              )
            })}
          </div>
        )}
      </div>
    )
  }

  // ── 项目详情视图 ──
  if (viewMode === 'project-detail' && currentProject) {
    return (
      <div className="p-8 max-w-4xl mx-auto animate-fade-in">
        <div className="flex items-center justify-between mb-6">
          <div className="flex items-center gap-3">
            <button onClick={() => { setViewMode('overview'); setCurrentProject(null) }}
              className="p-1.5 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 hover:text-dark-100 transition-colors">
              <ArrowLeft size={16} />
            </button>
            <MapPin size={16} className="text-blue-400" />
            <div>
              <h2 className="text-lg font-bold text-dark-50">{currentProject.project_name}</h2>
              <p className="text-dark-500 text-xs font-mono">{currentProject.project_path}</p>
            </div>
          </div>
          <div className="flex gap-2">
            <span className="flex items-center gap-1 text-xs px-2 py-1 rounded-full bg-blue-500/10 text-blue-400">{currentProject.tool_name}</span>
            <button onClick={() => handleOpenPath(currentProject.project_path)}
              className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors">
              <ExternalLink size={12} /> 在 Finder 中打开
            </button>
          </div>
        </div>
        <div className="bg-dark-900 border border-dark-800 rounded-xl overflow-hidden">
          <div className="px-4 py-2 border-b border-dark-800 bg-dark-900/50">
            <span className="text-xs text-dark-500">{currentProject.data_items.length} 项数据 · 点击查看/编辑</span>
          </div>
          <div className="divide-y divide-dark-800">
            {currentProject.data_items.map((item, i) => (
              <button key={i} onClick={() => handleItemClick(item)}
                className="w-full flex items-center gap-3 px-4 py-3 hover:bg-dark-800/50 transition-colors text-left group">
                {getItemIcon(item.item_type)}
                <div className="flex-1 min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="text-sm text-dark-200 group-hover:text-blue-400 transition-colors">{item.name}</span>
                    <span className={`text-[10px] px-1.5 py-0.5 rounded-full ${getItemLabelColor(item.item_type)}`}>{getItemLabel(item.item_type)}</span>
                  </div>
                  {item.preview && <p className="text-[10px] text-dark-500 mt-0.5 truncate font-mono">{item.preview}</p>}
                </div>
                <span className="text-[10px] text-dark-600 shrink-0">{formatSize(item.size)}</span>
                <span className="text-[10px] text-dark-600 shrink-0">{formatDate(item.modified)}</span>
                <ChevronRight size={14} className="text-dark-600 group-hover:text-blue-400 transition-colors shrink-0" />
              </button>
            ))}
          </div>
        </div>
      </div>
    )
  }

  // ── 操作日志视图（全部可点击） ──
  if (viewMode === 'activity') {
    return (
      <div className="p-8 max-w-4xl mx-auto animate-fade-in">
        <div className="flex items-center justify-between mb-6">
          <div className="flex items-center gap-3">
            <button onClick={() => { setViewMode('overview'); setSelectedLogTool(null); setActivityLogs([]); setFilteredLogs([]); setExpandedLogId(null); setSearchTerm('') }}
              className="p-1.5 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 hover:text-dark-100 transition-colors">
              <ArrowLeft size={16} />
            </button>
            <Activity size={20} className="text-blue-400" />
            <div>
              <h2 className="text-lg font-bold text-dark-50">{selectedLogTool} · 操作日志</h2>
              <p className="text-dark-400 text-xs">{activityLogs.length} 条记录{searchTerm && ` · 筛选后 ${filteredLogs.length} 条`}</p>
            </div>
          </div>
          <div className="flex items-center gap-2">
            {/* 导出按钮 */}
            {activityLogs.length > 0 && (
              <>
                <button
                  onClick={() => exportLogs('json')}
                  className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors"
                  title="导出为 JSON"
                >
                  <Download size={14} /> JSON
                </button>
                <button
                  onClick={() => exportLogs('csv')}
                  className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors"
                  title="导出为 CSV"
                >
                  <Download size={14} /> CSV
                </button>
              </>
            )}
            <button onClick={() => { if (selectedLogTool) loadActivityLogs(selectedLogTool) }}
              className="p-1.5 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 transition-colors">
              <RefreshCw size={14} className={logsLoading ? 'animate-spin' : ''} />
            </button>
          </div>
        </div>

        {/* 搜索栏 */}
        <div className="mb-4">
          <div className="relative">
            <input
              type="text"
              value={searchTerm}
              onChange={(e) => setSearchTerm(e.target.value)}
              placeholder="搜索操作日志... (标题、详情、类型、模型、路径)"
              className="w-full px-4 py-2.5 pl-10 bg-dark-900 border border-dark-800 rounded-lg text-sm text-dark-200 
                         placeholder-dark-600 focus:outline-none focus:border-blue-500/50 transition-colors"
            />
            <Search size={16} className="absolute left-3 top-1/2 -translate-y-1/2 text-dark-600" />
            {searchTerm && (
              <button
                onClick={() => setSearchTerm('')}
                className="absolute right-3 top-1/2 -translate-y-1/2 text-dark-600 hover:text-dark-400 transition-colors"
              >
                <X size={14} />
              </button>
            )}
          </div>
        </div>
        <p className="text-[10px] text-dark-600 mt-1.5 ml-1">支持纯文本搜索</p>

        {logsLoading ? (
          <div className="flex items-center justify-center py-20 text-dark-500"><RefreshCw size={18} className="animate-spin mr-2" />加载中...</div>
        ) : activityLogs.length === 0 ? (
          <div className="text-center py-20 text-dark-500"><Activity size={32} className="mx-auto mb-3 opacity-30" /><p>未找到操作记录</p></div>
        ) : filteredLogs.length === 0 ? (
          <div className="text-center py-20 text-dark-500">
            <Search size={32} className="mx-auto mb-3 opacity-30" />
            <p>未找到匹配的记录</p>
            <p className="text-xs mt-1">尝试使用不同的关键词搜索</p>
          </div>
        ) : (
          <div className="space-y-1">
            {filteredLogs.map(log => {
              const clickable = isLogClickable(log)
              const isExpanded = expandedLogId === log.id
              return (
                <div key={log.id}>
                  <div
                    onClick={() => handleLogClick(log)}
                    className={`
                      flex items-start gap-3 px-4 py-3 rounded-lg transition-colors
                      ${clickable ? 'hover:bg-dark-800/50 cursor-pointer group' : 'hover:bg-dark-900/50'}
                    `}
                  >
                    <div className="mt-0.5 shrink-0">{getLogIcon(log.log_type)}</div>
                    <div className="flex-1 min-w-0">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className={`text-[10px] px-1.5 py-0.5 rounded-full ${getLogLabelColor(log.log_type)}`}>
                          {getLogLabel(log.log_type)}
                        </span>
                        <span className="text-sm text-dark-200 group-hover:text-blue-400 transition-colors">{log.title}</span>
                        {log.model && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded-full text-blue-400 bg-blue-500/10">{log.model}</span>
                        )}
                        {/* 标记可操作性 */}
                        {log.file_path && !['ai_code'].includes(log.log_type) && (
                          <span className="text-[10px] text-blue-400/50 flex items-center gap-0.5">
                            <Edit3 size={8} /> 可编辑
                          </span>
                        )}
                      </div>
                      {log.detail && !isExpanded && (
                        <p className="text-xs text-dark-500 mt-1 line-clamp-2 font-mono">{log.detail}</p>
                      )}
                      {log.project_path && (
                        <p className="text-[10px] text-dark-600 mt-0.5 font-mono truncate">
                          📁 {log.project_path.replace(/^\/Users\/[^/]+/, '~')}
                        </p>
                      )}
                    </div>
                    <div className="shrink-0 text-right flex items-center gap-2">
                      <p className="text-[10px] text-dark-600">{formatDateFull(log.timestamp)}</p>
                      {clickable && (
                        log.file_path && !['ai_code'].includes(log.log_type)
                          ? <Edit3 size={12} className="text-dark-600 group-hover:text-blue-400 transition-colors" />
                          : <ChevronRight size={12} className={`text-dark-600 group-hover:text-blue-400 transition-colors transition-transform ${isExpanded ? 'rotate-90' : ''}`} />
                      )}
                    </div>
                  </div>

                  {/* 展开的详情面板 - 对没有 file_path 的记录 */}
                  {isExpanded && !log.file_path && (
                    <div className="ml-9 mr-4 mb-2 bg-dark-950 border border-dark-800 rounded-lg p-4 space-y-2">
                      {log.detail && (
                        <div>
                          <p className="text-[10px] text-dark-600 uppercase tracking-wider mb-1">详情</p>
                          <p className="text-xs text-dark-300 font-mono whitespace-pre-wrap leading-relaxed">{log.detail}</p>
                        </div>
                      )}
                      {log.extra && (
                        <div>
                          <p className="text-[10px] text-dark-600 uppercase tracking-wider mb-1">附加数据</p>
                          <pre className="text-xs text-dark-400 font-mono whitespace-pre-wrap leading-relaxed">
                            {(() => {
                              try { return JSON.stringify(JSON.parse(log.extra), null, 2) }
                              catch { return log.extra }
                            })()}
                          </pre>
                        </div>
                      )}
                      {log.project_path && (
                        <div>
                          <p className="text-[10px] text-dark-600 uppercase tracking-wider mb-1">项目路径</p>
                          <code className="text-xs text-dark-400 font-mono">{log.project_path}</code>
                        </div>
                      )}
                      <div className="flex items-center gap-3 pt-1">
                        <span className="text-[10px] text-dark-600">时间: {formatDateFull(log.timestamp)}</span>
                        <span className="text-[10px] text-dark-600">ID: {log.id.slice(0, 16)}...</span>
                      </div>
                    </div>
                  )}
                </div>
              )
            })}
          </div>
        )}
      </div>
    )
  }

  // ── 工具列表总览视图 ──
  return (
    <div className="p-8 max-w-4xl mx-auto animate-fade-in">
      <div className="flex items-center justify-between mb-8">
        <div>
          <h2 className="text-2xl font-bold text-dark-50">工具管理</h2>
          <p className="text-dark-400 text-sm mt-1">浏览各工具在项目中的数据记录</p>
        </div>
        <button onClick={load} className="p-2 rounded-lg bg-dark-800 hover:bg-dark-700 text-dark-400 transition-colors">
          <RefreshCw size={16} className={loading ? 'animate-spin' : ''} />
        </button>
      </div>

      {loading ? (
        <div className="flex items-center justify-center py-20 text-dark-500"><RefreshCw size={18} className="animate-spin mr-2" />扫描项目数据中...</div>
      ) : (
        <div className="space-y-4">
          {tools.map(tool => {
            const meta = toolMeta[tool.tool_name]
            const isFound = tool.status === 'found'
            const isExpanded = expandedTool === tool.tool_name
            const toolProjects = projectData.filter(p => p.tool_name === tool.tool_name)
            const totalItems = toolProjects.reduce((sum, p) => sum + p.data_items.length, 0)

            return (
              <div key={tool.tool_name} className="bg-dark-900 border border-dark-800 rounded-xl overflow-hidden hover:border-dark-700 transition-colors">
                {/* 工具头部 */}
                <button onClick={() => setExpandedTool(isExpanded ? null : tool.tool_name)}
                  className="w-full text-left p-5 flex items-start justify-between">
                  <div className="flex items-center gap-3">
                    <div className={`w-10 h-10 rounded-lg flex items-center justify-center ${isFound ? 'bg-emerald-500/10' : 'bg-dark-800'}`}>
                      <Bot size={20} className={isFound ? 'text-emerald-400' : 'text-dark-600'} />
                    </div>
                    <div>
                      <div className="flex items-center gap-2">
                        <h3 className="font-bold text-dark-100">{tool.tool_name}</h3>
                        {isFound && toolProjects.length > 0 && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-blue-500/10 text-blue-400">
                            {toolProjects.length} 个项目 · {totalItems} 条记录
                          </span>
                        )}
                      </div>
                      <p className="text-xs text-dark-500">{meta?.desc || '未知工具'}</p>
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    {isFound ? (
                      <span className="flex items-center gap-1 text-xs text-emerald-400 bg-emerald-500/10 px-2 py-1 rounded-full">
                        <CheckCircle size={12} /> 已发现
                      </span>
                    ) : (
                      <span className="flex items-center gap-1 text-xs text-dark-500 bg-dark-800 px-2 py-1 rounded-full">
                        <XCircle size={12} /> 未安装
                      </span>
                    )}
                    {isExpanded ? <ChevronDown size={16} className="text-dark-500" /> : <ChevronRight size={16} className="text-dark-500" />}
                  </div>
                </button>

                {/* 展开详情 */}
                {isExpanded && isFound && (
                  <div className="px-5 pb-5 border-t border-dark-800 pt-4">
                    {/* 操作日志入口 - 核心功能 */}
                    <div className="mb-4">
                      <button
                        onClick={() => { loadActivityLogs(tool.tool_name); setViewMode('activity') }}
                        className="w-full flex items-center gap-3 px-4 py-3 bg-gradient-to-r from-blue-600/10 to-purple-600/10 
                                   rounded-lg border border-blue-500/20 hover:border-blue-500/40 transition-all cursor-pointer group"
                      >
                        <Activity size={18} className="text-blue-400 group-hover:text-blue-300 transition-colors" />
                        <div className="flex-1 text-left">
                          <span className="text-sm text-blue-300 font-medium group-hover:text-blue-200 transition-colors">
                            查看操作日志
                          </span>
                          <p className="text-[10px] text-dark-400">
                            {tool.tool_name === 'Cursor' && 'AI 代码追踪 · 对话记录 · 提交评分'}
                            {tool.tool_name === 'CodeBuddy' && '用户记忆 · 自动化规则 · 运行记录'}
                            {tool.tool_name === 'Claude Code' && '项目指令 · 配置文件'}
                          </p>
                        </div>
                        <ChevronRight size={16} className="text-blue-400/50 group-hover:text-blue-400 transition-colors" />
                      </button>
                    </div>

                    {/* 项目数据列表 */}
                    {toolProjects.length > 0 && (
                      <div className="mb-4">
                        <p className="text-[10px] font-bold uppercase tracking-wider text-dark-600 mb-3">项目数据记录</p>
                        <div className="space-y-2">
                          {toolProjects.map((proj, i) => (
                            <div key={i}
                              onClick={() => { setCurrentProject(proj); setViewMode('project-detail') }}
                              className="flex items-center gap-3 px-3 py-2.5 bg-dark-950/50 rounded-lg border border-dark-800
                                         hover:border-blue-500/30 hover:bg-dark-800/30 transition-all cursor-pointer group">
                              <MapPin size={14} className="text-dark-600 group-hover:text-blue-400 transition-colors shrink-0" />
                              <div className="flex-1 min-w-0">
                                <div className="flex items-center gap-2">
                                  <span className="text-xs text-dark-200 font-medium group-hover:text-blue-400 transition-colors">{proj.project_name}</span>
                                  <span className="text-[10px] text-dark-600">{proj.data_items.length} 项</span>
                                </div>
                                <code className="block text-[10px] text-dark-500 font-mono truncate">
                                  {proj.project_path.replace(/^\/Users\/[^/]+/, '~')}
                                </code>
                              </div>
                              <div className="flex items-center gap-1 shrink-0">
                                {[...new Set(proj.data_items.map(d => d.item_type))].slice(0, 4).map(t => (
                                  <span key={t} className={`text-[10px] px-1.5 py-0.5 rounded-full ${getItemLabelColor(t)}`}>{getItemLabel(t)}</span>
                                ))}
                                <ChevronRight size={14} className="text-dark-600 group-hover:text-blue-400 transition-colors" />
                              </div>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}

                    {/* 全局配置目录 */}
                    <div>
                      <p className="text-[10px] font-bold uppercase tracking-wider text-dark-600 mb-3">全局配置</p>
                      <div className="space-y-2">
                        {(meta?.globalPaths || []).map((p, i) => (
                          <div key={i} className="flex items-center gap-2 px-3 py-2.5 bg-dark-950/50 rounded-lg border border-dark-800
                                                  hover:border-blue-500/30 hover:bg-dark-800/30 transition-all cursor-pointer group"
                            onClick={() => handleBrowseDir(p.path)}>
                            <FolderOpen size={14} className="text-dark-600 group-hover:text-blue-400 transition-colors shrink-0" />
                            <div className="flex-1 min-w-0">
                              <span className="text-xs text-dark-300 font-medium group-hover:text-blue-400 transition-colors">{p.label}</span>
                              <code className="block text-[10px] text-dark-500 font-mono truncate">{p.path}</code>
                            </div>
                            <div className="flex items-center gap-1 shrink-0">
                              <button onClick={(e) => { e.stopPropagation(); handleOpenPath(p.path) }}
                                className="p-1 rounded text-dark-600 hover:text-blue-400 transition-colors" title="在 Finder 中打开">
                                <ExternalLink size={12} />
                              </button>
                              <ChevronRight size={14} className="text-dark-600 group-hover:text-blue-400 transition-colors" />
                            </div>
                          </div>
                        ))}
                      </div>
                    </div>

                    {toolProjects.length === 0 && (
                      <div className="text-center py-4 text-dark-500 text-xs">在工作目录下未发现该项目级数据</div>
                    )}
                  </div>
                )}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
