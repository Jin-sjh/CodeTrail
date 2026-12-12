import { useEffect, useState } from 'react'
import { Database, RefreshCw, Trash2 } from 'lucide-react'
import type { IngestReport, IngestStatus, IngestTrigger } from '../types'
import { invoke } from '../utils/tauri'

/** 采集进行中时查询状态的间隔（design.md D10）。 */
const POLL_MS = 2000

const TRIGGER_LABEL: Record<IngestTrigger, string> = {
  startup: '启动时采集',
  manual: '手动采集',
  rebuild: '删除并重建',
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleString('zh-CN', { hour12: false })
}

function Summary({ report }: { report: IngestReport }) {
  return (
    <div data-testid="ingest-summary" className="space-y-1 text-xs text-dark-300">
      <p>
        <span className="text-dark-100">{TRIGGER_LABEL[report.trigger]}</span>
        <span className="text-dark-500"> · {formatTime(report.finished_at_ms)}</span>
      </p>
      {report.error ? (
        <p className="text-red-400">失败：{report.error}</p>
      ) : (
        <>
          <p>
            文件 {report.files_total} 个：处理 {report.files_processed}，跳过 {report.files_skipped}，失败{' '}
            {report.files_failed}，来源已不存在 {report.files_newly_missing}
          </p>
          <p className="text-dark-500">
            写入轮次 {report.turns_written}、动作 {report.actions_written}；跨文件重复的身份{' '}
            {report.duplicate_identities} 个；遮蔽 {report.masked} 处
          </p>
        </>
      )}
    </div>
  )
}

export default function Settings() {
  const [status, setStatus] = useState<IngestStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [confirming, setConfirming] = useState(false)
  // 改变它会重新开始一轮状态查询
  const [pollKey, setPollKey] = useState(0)

  useEffect(() => {
    let cancelled = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const poll = async () => {
      try {
        const s = (await invoke('get_ingest_status')) as IngestStatus
        if (cancelled) return
        setStatus(s)
        if (s.running) timer = setTimeout(poll, POLL_MS)
      } catch (e) {
        if (!cancelled) setError(String(e))
      }
    }
    poll()
    return () => {
      cancelled = true
      if (timer) clearTimeout(timer)
    }
  }, [pollKey])

  const run = async (command: 'ingest_now' | 'rebuild_trace_store') => {
    setBusy(true)
    setError(null)
    try {
      const report = (await invoke(command)) as IngestReport
      setStatus({ running: false, last: report })
    } catch (e) {
      setError(String(e))
      setPollKey((k) => k + 1)
    } finally {
      setBusy(false)
    }
  }

  const running = status?.running ?? false
  // 状态还没取到时先禁用；取状态出错时放开，让用户能手动重试
  const disabled = running || busy || (status === null && error === null)

  return (
    <div className="p-8 max-w-3xl space-y-6">
      <h1 className="text-2xl font-bold">设置</h1>

      <section className="p-5 rounded-xl border border-dark-800 bg-dark-900 space-y-4">
        <div className="flex items-center gap-2">
          <Database size={16} className="text-blue-400" />
          <h2 className="text-sm font-medium text-dark-100">本地 Trace 库</h2>
        </div>
        <p className="text-xs text-dark-500">
          把 Claude Code 的会话记录采集到本机的库里，密钥在入库前遮蔽。应用启动时会自动采集一次。
        </p>

        <div className="min-h-[3rem]">
          {running || busy ? (
            <p className="text-xs text-blue-400">正在采集…</p>
          ) : status?.last ? (
            <Summary report={status.last} />
          ) : status ? (
            <p className="text-xs text-dark-500">还没有采集结果</p>
          ) : null}
        </div>

        {error && (
          <p role="alert" className="text-xs text-red-400">
            {error}
          </p>
        )}

        <div className="flex gap-2">
          <button
            onClick={() => run('ingest_now')}
            disabled={disabled}
            className="flex items-center gap-1.5 px-3 py-1.5 bg-blue-600 hover:bg-blue-700 disabled:opacity-50 disabled:cursor-not-allowed text-white text-xs rounded-lg transition-colors"
          >
            <RefreshCw size={12} /> 立即采集
          </button>
          <button
            onClick={() => setConfirming(true)}
            disabled={disabled}
            className="flex items-center gap-1.5 px-3 py-1.5 bg-dark-800 hover:bg-dark-700 disabled:opacity-50 disabled:cursor-not-allowed text-dark-300 text-xs rounded-lg transition-colors"
          >
            <Trash2 size={12} /> 删除并重建库
          </button>
        </div>
      </section>

      {confirming && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60">
          <div
            role="dialog"
            aria-modal="true"
            aria-labelledby="confirm-rebuild-title"
            className="w-full max-w-lg mx-4 p-5 rounded-xl border border-dark-700 bg-dark-900 shadow-xl"
          >
            <h3 id="confirm-rebuild-title" className="text-sm font-medium text-dark-100 mb-2">
              删除并重建库
            </h3>
            <p className="text-xs text-dark-300 mb-1">将从现有的会话文件重新采集一个新库，成功后替换现在的库。</p>
            <p className="text-xs text-amber-400 mb-4">
              来源已被清理的会话，重建后不会再有。重建失败时现在的库保持不变。
            </p>
            <div className="flex justify-end gap-2">
              <button
                onClick={() => setConfirming(false)}
                className="px-3 py-1.5 bg-dark-800 hover:bg-dark-700 text-dark-300 text-xs rounded-lg transition-colors"
              >
                取消
              </button>
              <button
                autoFocus
                onClick={() => {
                  setConfirming(false)
                  run('rebuild_trace_store')
                }}
                className="px-3 py-1.5 bg-red-600 hover:bg-red-700 text-white text-xs rounded-lg transition-colors"
              >
                确认重建
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
