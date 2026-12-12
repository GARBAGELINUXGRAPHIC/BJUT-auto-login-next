// Development-only fixtures. This module is excluded from production builds.
// Preview commands never call campus services, the keychain, or local storage.
import { mockIPC } from '@tauri-apps/api/mocks'
import { emit } from '@tauri-apps/api/event'
import type { Accounts, Level, Settings, Snapshot, TrafficSnapshot } from './client'

type Entry = { id: number; at: number; level: Level; message: string }
export function installPreview() {
  const query = new URLSearchParams(location.search)
  const state = query.get('preview')
  const empty = state === 'empty'
  let settings: Settings = {
    authMode: 'dual', monitorMode: state === 'tcp-warning' ? 'tcp_keep_alive' : 'http', pollingInterval: 10000,
    autoAuthEnabled: true, autoUpdate: true, startOnLogin: false,
    theme: query.get('theme') === 'dark' ? 'dark' : 'light', logLevel: 'debug',
    ipv4TestUrl: 'http://www.msftconnecttest.com/connecttest.txt',
    ipv6TestUrl: 'http://ipv6.msftconnecttest.com/connecttest.txt',
    addressGroups: { sushe: ['10.21.221.98'], wlgn: ['wlgn.bjut.edu.cn'], lgn: ['lgn.bjut.edu.cn'], lgn6: ['lgn6.bjut.edu.cn'] },
  }
  let accounts: Accounts = empty ? { entries: [], selected: null } : {
    entries: [
      { username: '2026000001', password: 'preview-only' },
      { username: '2026000002', password: 'preview-secondary' },
    ],
    selected: 0,
  }
  let snapshot: Snapshot | null = empty ? null : {
    checkedAt: Date.now(),
    connectivity: { ipv4: state !== 'offline', ipv6: state !== 'offline' && state !== 'partial' },
  }
  function sampleTraffic(usedTraffic = '28.64 GB'): TrafficSnapshot {
    return { updatedAt: Date.now(), data: { usedTraffic, totalTraffic: '100 GB', balance: '¥ 36.50' } }
  }
  let traffic = empty || state === 'offline' ? null : sampleTraffic(state === 'limit' ? '96.80 GB' : undefined)
  let nextId = 0
  const entry = (level: Level, message: string): Entry => ({ id: ++nextId, at: Date.now(), level, message })
  let logs: Entry[] = empty ? [] : [
    entry('info', '已加载偏好设置，后台检测已启动'),
    entry('info', '自动认证已开启'),
    entry('debug', '正在检测 IPv4 / IPv6 连通性'),
    entry(state === 'offline' ? 'warn' : 'info', state === 'offline' ? '网络暂不可用，等待下一次检测' : '网络状态检测完成'),
    entry('info', '界面预览：当前展示的是示例数据'),
  ]
  async function addLog(level: Level, message: string) {
    const value = entry(level, message)
    logs.push(value)
    await emit('log-entry', value)
    return value
  }
  mockIPC(async (command, args = {}) => {
    const payload = args as Record<string, unknown>
    switch (command) {
      case 'initial_state': return { settings, snapshot, traffic, logs, transport: 'preview', tcpWarning: state === 'tcp-warning' && settings.monitorMode === 'tcp_keep_alive', release: null }
      case 'get_accounts': return accounts
      case 'set_accounts': accounts = payload.value as Accounts; return
      case 'save_settings':
        settings = payload.value as Settings
        await addLog('info', '预览偏好已更新（仅本次页面有效）')
        return settings
      case 'refresh_traffic':
        await new Promise(resolve => setTimeout(resolve, 600))
        traffic = sampleTraffic()
        await emit('traffic-status', traffic)
        await addLog('info', '流量信息已刷新')
        return
      case 'login':
      case 'refresh':
        await new Promise(resolve => setTimeout(resolve, 600))
        snapshot = {
          checkedAt: Date.now(), connectivity: { ipv4: settings.authMode === 'lgn6-only' ? null : true, ipv6: true },
        }
        if (command === 'login') {
          traffic = sampleTraffic()
          await emit('traffic-status', traffic)
        }
        await addLog('info', command === 'login' ? '模拟认证完成，校园网络已连接' : '网络状态已刷新')
        return snapshot
      case 'clear_logs': logs = []; return nextId
      case 'record_error': return addLog('error', String(payload.message))
      case 'test_endpoint': await new Promise(resolve => setTimeout(resolve, 400)); return true
      case 'check_updates':
        await new Promise(resolve => setTimeout(resolve, 400))
        await emit('release', { version: '2.2.0-preview', releaseNotes: '此为更新弹窗的界面预览。\n\n更清晰的连接状态，更轻盈的校园网络体验。' })
        return
      case 'dismiss_release': return
      case 'open_download': await addLog('info', '预览模式不会打开下载页面'); return
      case 'open_devtools': await addLog('info', '预览模式请直接使用浏览器开发者工具'); return
      default: throw new Error(`Unsupported preview command: ${command}`)
    }
  }, { shouldMockEvents: true })
}
