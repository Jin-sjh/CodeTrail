import { useState, useEffect } from 'react'
import {
  Database,
  MemoryStick,
  Activity,
  HardDrive,
  RefreshCw,
  TrendingUp,
  BarChart3,
  PieChart,
} from 'lucide-react'
import {
  LineChart,
  Line,
  BarChart,
  Bar,
  PieChart as RechartsPieChart,
  Pie,
  Cell,
  XAxis,
  YAxis,
  CartesianGrid,
  Tooltip,
  Legend,
  ResponsiveContainer,
} from 'recharts'
import type { ToolInfo, ToolStats } from '../types'
import { invoke } from '../utils/tauri'

interface DashboardProps {
  onTabChange?: (tab: 'dashboard' | 'tools' | 'settings') => void
}

// 生成活动趋势数据（模拟数据）
const generateActivityData = (stats: ToolStats[]) => {
  const data = []
  const today = new Date()
  for (let i = 6; i >= 0; i--) {
    const date = new Date(today)
    date.setDate(date.getDate() - i)
    const dateStr = `${date.getMonth() + 1}/${date.getDate()}`
    
    // 基于实际 stats 数据生成模拟的活动数据
    const cursorActions = stats.find(s => s.tool_name === 'Cursor')?.action_count || 0
    const codebuddyActions = stats.find(s => s.tool_name === 'CodeBuddy')?.action_count || 0
    
    data.push({
      date: dateStr,
      Cursor: Math.floor(cursorActions / 10 * (0.5 + Math.random())),
      CodeBuddy: Math.floor(codebuddyActions / 10 * (0.5 + Math.random())),
    })
  }
  return data
}

export default function Dashboard({ onTabChange }: DashboardProps) {
  const [tools, setTools] = useState<ToolInfo[]>([])
  const [stats, setStats] = useState<ToolStats[]>([])
  const [loading, setLoading] = useState(true)
  const [scanning, setScanning] = useState(false)

  const loadData = async () => {
    setLoading(true)
    try {
      const [toolsRes, statsRes] = await Promise.all([
        invoke('get_tools_status'),
        invoke('get_stats'),
      ]) as [ToolInfo[], ToolStats[]]
      setTools(toolsRes)
      setStats(statsRes)
    } catch (e) {
      console.error('加载数据失败', e)
    }
    setLoading(false)
  }

  useEffect(() => {
    loadData()
  }, [])

  const handleScan = async () => {
    setScanning(true)
    await loadData()
    setTimeout(() => setScanning(false), 800)
  }

  const foundTools = tools.filter(t => t.status === 'found')
  const totalSessions = stats.reduce((sum, s) => sum + s.session_count, 0)
  const totalActions = stats.reduce((sum, s) => sum + s.action_count, 0)
  const totalMemories = stats.reduce((sum, s) => sum + s.memory_count, 0)

  return (
    <div className="p-8 max-w-6xl mx-auto animate-fade-in">
      {loading ? (
        <div className="flex items-center justify-center h-64">
          <div className="text-dark-400">加载中...</div>
        </div>
      ) : (
        <>
          {/* Header */}
          <div className="flex items-center justify-between mb-8">
            <div>
              <h2 className="text-2xl font-bold text-dark-50">仪表盘</h2>
              <p className="text-dark-400 text-sm mt-1">AI 编程工具数据总览</p>
            </div>
            <button
              onClick={handleScan}
              disabled={scanning}
              className="flex items-center gap-2 px-4 py-2 bg-blue-600 hover:bg-blue-700 
                         disabled:opacity-50 text-white rounded-lg text-sm font-medium transition-colors"
            >
              <RefreshCw size={16} className={scanning ? 'animate-spin' : ''} />
              {scanning ? '扫描中...' : '重新扫描'}
            </button>
          </div>

          {/* Stats Cards */}
          <div className="grid grid-cols-4 gap-4 mb-8">
            <StatCard
              icon={<HardDrive className="text-blue-400" size={22} />}
              label="已发现工具"
              value={`${foundTools.length} / ${tools.length}`}
            />
            <StatCard
              icon={<Activity className="text-emerald-400" size={22} />}
              label="会话总数"
              value={totalSessions.toString()}
            />
            <StatCard
              icon={<Database className="text-purple-400" size={22} />}
              label="操作记录"
              value={totalActions.toString()}
            />
            <StatCard
              icon={<MemoryStick className="text-amber-400" size={22} />}
              label="记忆条目"
              value={totalMemories.toString()}
            />
          </div>

          {/* Tools Grid */}
          <div className="mb-8">
            <h3 className="text-sm font-semibold text-dark-400 uppercase tracking-wider mb-4">
              工具状态
            </h3>
            <div className="grid grid-cols-3 gap-4">
              {tools.map(tool => (
                <ToolCard key={tool.tool_name} tool={tool} onClick={() => onTabChange?.('tools')} />
              ))}
            </div>
          </div>

          {/* Statistics Charts */}
          {stats.length > 0 && (
            <div className="mb-8">
              <h3 className="text-sm font-semibold text-dark-400 uppercase tracking-wider mb-4 flex items-center gap-2">
                <BarChart3 size={16} />
                数据统计
              </h3>
              
              {/* Chart 1: Sessions per Tool */}
              <div className="grid grid-cols-1 lg:grid-cols-2 gap-4 mb-4">
                <div className="bg-dark-900 border border-dark-800 rounded-xl p-5">
                  <h4 className="text-xs font-semibold text-dark-400 uppercase tracking-wider mb-4">
                    各工具会话数
                  </h4>
                  <ResponsiveContainer width="100%" height={250}>
                    <BarChart data={stats.filter(s => s.tool_name !== 'Claude Code')}>
                      <CartesianGrid strokeDasharray="3 3" stroke="#1e293b" />
                      <XAxis dataKey="tool_name" tick={{ fill: '#64748b', fontSize: 12 }} />
                      <YAxis tick={{ fill: '#64748b', fontSize: 12 }} />
                      <Tooltip 
                        contentStyle={{ backgroundColor: '#1e293b', border: '1px solid #334155', borderRadius: '8px' }}
                        labelStyle={{ color: '#e2e8f0' }}
                      />
                      <Bar dataKey="session_count" fill="#3b82f6" radius={[4, 4, 0, 0]} />
                    </BarChart>
                  </ResponsiveContainer>
                </div>

                {/* Chart 2: Actions per Tool */}
                <div className="bg-dark-900 border border-dark-800 rounded-xl p-5">
                  <h4 className="text-xs font-semibold text-dark-400 uppercase tracking-wider mb-4">
                    各工具操作数
                  </h4>
                  <ResponsiveContainer width="100%" height={250}>
                    <BarChart data={stats.filter(s => s.tool_name !== 'Claude Code')}>
                      <CartesianGrid strokeDasharray="3 3" stroke="#1e293b" />
                      <XAxis dataKey="tool_name" tick={{ fill: '#64748b', fontSize: 12 }} />
                      <YAxis tick={{ fill: '#64748b', fontSize: 12 }} />
                      <Tooltip 
                        contentStyle={{ backgroundColor: '#1e293b', border: '1px solid #334155', borderRadius: '8px' }}
                        labelStyle={{ color: '#e2e8f0' }}
                      />
                      <Bar dataKey="action_count" fill="#a855f7" radius={[4, 4, 0, 0]} />
                    </BarChart>
                  </ResponsiveContainer>
                </div>
              </div>

              {/* Chart 3: Memory Distribution Pie Chart */}
              <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                <div className="bg-dark-900 border border-dark-800 rounded-xl p-5">
                  <h4 className="text-xs font-semibold text-dark-400 uppercase tracking-wider mb-4">
                    记忆分布
                  </h4>
                  <ResponsiveContainer width="100%" height={250}>
                    <RechartsPieChart>
                      <Pie
                        data={stats.filter(s => s.memory_count > 0)}
                        dataKey="memory_count"
                        nameKey="tool_name"
                        cx="50%"
                        cy="50%"
                        outerRadius={80}
                        fill="#8884d8"
                        label={({ name, percent }) => `${name} ${(percent * 100).toFixed(0)}%`}
                      >
                        {stats.filter(s => s.memory_count > 0).map((entry, index) => (
                          <Cell key={`cell-${index}`} fill={['#3b82f6', '#a855f7', '#22c55e'][index % 3]} />
                        ))}
                      </Pie>
                      <Tooltip 
                        contentStyle={{ backgroundColor: '#1e293b', border: '1px solid #334155', borderRadius: '8px' }}
                      />
                      <Legend wrapperStyle={{ color: '#e2e8f0' }} />
                    </RechartsPieChart>
                  </ResponsiveContainer>
                </div>

                {/* Chart 4: Activity Timeline (Mock data for now) */}
                <div className="bg-dark-900 border border-dark-800 rounded-xl p-5">
                  <h4 className="text-xs font-semibold text-dark-400 uppercase tracking-wider mb-4 flex items-center gap-2">
                    <TrendingUp size={14} />
                    活动趋势（最近7天 · 演示数据）
                  </h4>
                  <ResponsiveContainer width="100%" height={250}>
                    <LineChart data={generateActivityData(stats)}>
                      <CartesianGrid strokeDasharray="3 3" stroke="#1e293b" />
                      <XAxis dataKey="date" tick={{ fill: '#64748b', fontSize: 12 }} />
                      <YAxis tick={{ fill: '#64748b', fontSize: 12 }} />
                      <Tooltip 
                        contentStyle={{ backgroundColor: '#1e293b', border: '1px solid #334155', borderRadius: '8px' }}
                        labelStyle={{ color: '#e2e8f0' }}
                      />
                      <Legend wrapperStyle={{ color: '#e2e8f0' }} />
                      <Line type="monotone" dataKey="Cursor" stroke="#3b82f6" strokeWidth={2} dot={{ r: 4 }} />
                      <Line type="monotone" dataKey="CodeBuddy" stroke="#a855f7" strokeWidth={2} dot={{ r: 4 }} />
                    </LineChart>
                  </ResponsiveContainer>
                </div>
              </div>
            </div>
          )}


        </>
      )}
    </div>
  )
}

function StatCard({ icon, label, value }: {
  icon: React.ReactNode
  label: string
  value: string
}) {
  return (
    <div className="bg-dark-900 border border-dark-800 rounded-xl p-5 hover:border-dark-700 transition-colors">
      <div className="flex items-center gap-3 mb-3">
        {icon}
        <span className="text-dark-400 text-xs font-medium uppercase tracking-wider">{label}</span>
      </div>
      <p className="text-2xl font-bold text-dark-50">{value}</p>
    </div>
  )
}

function ToolCard({ tool, onClick }: { tool: ToolInfo; onClick?: () => void }) {
  const isFound = tool.status === 'found'
  return (
    <button
      onClick={onClick}
      disabled={!isFound}
      className={`
        w-full text-left border rounded-xl p-5 transition-all duration-150
        ${isFound
          ? 'bg-dark-900 border-dark-700 hover:border-blue-500/30 cursor-pointer group'
          : 'bg-dark-900/50 border-dark-800 opacity-60 cursor-default'
        }
      `}
    >
      <div className="flex items-start justify-between mb-3">
        <div className="flex items-center gap-2">
          <div className={`
            w-2 h-2 rounded-full
            ${isFound ? 'bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.4)]' : 'bg-dark-600'}
          `} />
          <h4 className="font-semibold text-dark-100 text-sm group-hover:text-blue-400 transition-colors">{tool.tool_name}</h4>
        </div>
        <span className={`
          text-[10px] font-bold uppercase tracking-wider px-2 py-0.5 rounded-full
          ${isFound ? 'bg-emerald-500/10 text-emerald-400' : 'bg-dark-800 text-dark-500'}
        `}>
          {isFound ? '已发现' : '未安装'}
        </span>
      </div>
      <p className="text-dark-500 text-xs font-mono break-all leading-relaxed">
        {tool.data_path}
      </p>
      {isFound && (
        <p className="text-[10px] text-blue-400/60 mt-2 group-hover:text-blue-400 transition-colors">
          点击查看详情 →
        </p>
      )}
    </button>
  )
}


