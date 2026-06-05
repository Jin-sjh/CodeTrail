import { useState } from 'react'
import Sidebar from './components/Sidebar'
import Dashboard from './pages/Dashboard'
import Tools from './pages/Tools'
import type { TabType } from './types'

function App() {
  const [activeTab, setActiveTab] = useState<TabType>('dashboard')

  return (
    <div className="flex h-screen bg-dark-950 text-dark-100 overflow-hidden">
      <Sidebar activeTab={activeTab} onTabChange={setActiveTab} />
      <main className="flex-1 overflow-y-auto">
        {activeTab === 'dashboard' && <Dashboard onTabChange={setActiveTab} />}
        {activeTab === 'tools' && <Tools />}
        {activeTab === 'settings' && (
          <div className="flex items-center justify-center h-full text-dark-400">
            <div className="text-center">
              <p className="text-2xl mb-2">⚙️</p>
              <p>设置 - 开发中</p>
            </div>
          </div>
        )}
      </main>
    </div>
  )
}

export default App
