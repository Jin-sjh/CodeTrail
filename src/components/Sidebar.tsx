import type { TabType } from '../types'
import {
  LayoutDashboard,
  Bot,
  Settings,
  GitBranch,
} from 'lucide-react'

interface SidebarProps {
  activeTab: TabType
  onTabChange: (tab: TabType) => void
}

const menuItems: { id: TabType; label: string; icon: React.ReactNode }[] = [
  { id: 'dashboard', label: '仪表盘', icon: <LayoutDashboard size={20} /> },
  { id: 'tools', label: '工具管理', icon: <Bot size={20} /> },
  { id: 'settings', label: '设置', icon: <Settings size={20} /> },
]

export default function Sidebar({ activeTab, onTabChange }: SidebarProps) {
  return (
    <aside className="w-56 bg-dark-900 border-r border-dark-800 flex flex-col shrink-0">
      {/* Logo */}
      <div className="p-5 border-b border-dark-800">
        <div className="flex items-center gap-2">
          <GitBranch className="text-blue-400" size={24} />
          <div>
            <h1 className="text-lg font-bold text-dark-50">CodeTrail</h1>
            <p className="text-[10px] text-dark-500">AI trace 可视化</p>
          </div>
        </div>
      </div>

      {/* Navigation */}
      <nav className="flex-1 p-3 space-y-1">
        {menuItems.map((item) => (
          <button
            key={item.id}
            onClick={() => onTabChange(item.id)}
            className={`
              w-full flex items-center gap-3 px-3 py-2.5 rounded-lg text-sm
              transition-all duration-150
              ${activeTab === item.id
                ? 'bg-blue-500/15 text-blue-400 shadow-[inset_0_1px_0_0_rgba(59,130,246,0.1)]'
                : 'text-dark-400 hover:bg-dark-800 hover:text-dark-200'
              }
            `}
          >
            {item.icon}
            <span className="font-medium">{item.label}</span>
          </button>
        ))}
      </nav>

      {/* Bottom info */}
      <div className="p-4 border-t border-dark-800">
        <p className="text-[10px] text-dark-600 text-center">
          v0.1.0 · CodeTrail
        </p>
      </div>
    </aside>
  )
}
