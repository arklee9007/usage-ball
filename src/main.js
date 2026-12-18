import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import { getCurrentWindow } from '@tauri-apps/api/window'
import { mount } from './orb.js'
import { mountDrop } from './drop.js'
import { installResize, preferredSize } from './resize.js'
import brandLogo from './marks/brand-logo.png'
import './style.css'
const container=document.querySelector('#app')
const native=Boolean(window.__TAURI_INTERNALS__)
const agents=[['codex','Codex'],['agy','Antigravity'],['claude','Claude']]
const panel=()=>surface.level===2
const badge=key=>'<span class="logo '+key+'" aria-hidden="true"></span>'
const tabs = [['quota','额度'],['history','消耗历史'],['projects','项目快照'],['sync','同步设置']]
const states = {
  timeout:'同步超时 · 使用上次同步', online: '已同步', offline: '离线 · 使用上次同步', missing: '找不到本机 CLI',
  'signed-out': '未登录', 'identity-unknown': '登录账号无法确认',
  changed: '账号已切换，等待重试', pending: '等待同步', placeholder: '未登录',
  historical: '历史账号 · 本机记录',
}
const sourceNames = {'codex-session':'Codex 会话','agy-plugin':'Usage Monitor','agy-transcript':'AGY 会话','agy-cli-log':'AGY 会话（CLI 已确认账号）'}
const safe = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]))
const fmt = new Intl.NumberFormat('zh-CN')
const money = new Intl.NumberFormat('en-US', {minimumFractionDigits:2, maximumFractionDigits:2})
const full = (n) => typeof n === 'number' ? fmt.format(n) : '—'
const short = (n) => {
  if (typeof n !== 'number') return '—'
  for (const [limit, suffix] of [[1e9,'B'],[1e6,'M'],[1e3,'K']]) {
    if (n >= limit) return (n/limit).toFixed(1) + suffix
  }
  return full(n)
}
const costNote = '* 按各模型公开单价估算 API 等值，可能仅覆盖部分用量，实际费用以订阅账单为准。— 表示暂无可用数据。'
const zones=[['','跟随系统'],['Asia/Shanghai','北京时间'],['Asia/Tokyo','东京'],['America/New_York','纽约'],['America/Los_Angeles','洛杉矶'],['Europe/London','伦敦'],['UTC','UTC']]
const quickZones=zones.filter(([id])=>id!=='UTC')
const zoneLabel=()=> '时区（'+(zones.find(([id])=>id===prefs.timeZone)??zones[0])[1].replace('跟随','').replace('时间','')+'）'
let expandedDock=localStorage.getItem('usage-ball.expanded-dock')!=='false'
const dockLabel=()=>expandedDock?'吸附开':'吸附关'
let hideEmail=localStorage.getItem('usage-ball.hide-email')!=='false'
const zone=()=>prefs.timeZone||undefined
let formatZone, calendar, clock
function dateFormats() {
  if(!calendar||formatZone!==zone()) {
    formatZone=zone()
    calendar=new Intl.DateTimeFormat('sv-SE',{timeZone:formatZone})
    clock=new Intl.DateTimeFormat('zh-CN',{
      timeZone:formatZone,month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',hour12:false,
    })
  }
}
function today() {
  dateFormats()
  return new Date(calendar.format(Date.now())+'T12:00:00')
}
function time(seconds) {
  dateFormats()
  return seconds?clock.format(seconds*1000).replaceAll('/','-'):'—'
}
const pct = (n) => n == null ? '—' : n > 0 && n < 1 ? '<1%' : Math.round(n) + '%'
const metric = (stat, identified) => identified && (prefs.agent !== 'agy' || stat?.rows) ? short(stat?.tokens) : '—'
const clampOpacity = v => Math.min(100, Math.max(40, Math.round(Number(v) || 80)))
const savedOpacity = clampOpacity(localStorage.getItem('usage-ball.opacity') ?? 80)
let prefs = {theme:'dark',agent:'codex',group:0,pinned:true,syncMinutes:15,timeZone:'',syncOnStart:true,opacity:savedOpacity}
const expiryDrafts = new Map()
let expiryStatus = ''
function effectiveOpacity(next, theme = prefs.theme) {
  return theme === 'light' ? 64 + (next - 40) * (36 / 60) : next
}
function applyOpacity(value = prefs.opacity) {
  const next = clampOpacity(value)
  const t = (next - 40) / 60
  const isLight = prefs.theme === 'light'
  prefs.opacity = next
  const style = document.documentElement.style
  style.setProperty('--bg-opacity', String(effectiveOpacity(next) / 100))
  style.setProperty('--opacity-t', t.toFixed(4))
  style.setProperty('--bg-blur', isLight ? '22px' : (1 + 21 * t).toFixed(1) + 'px')
  style.setProperty('--bg-saturate', isLight ? '1.5' : (1 + 0.16 * t).toFixed(2))
  localStorage.setItem('usage-ball.opacity', String(next))
  return next
}
function syncOpacityUi(next) {
  const slider = document.getElementById('bg-opacity')
  if (slider && slider.value !== String(next)) slider.value = String(next)
  const readout = container.querySelector('.opacity-value')
  if (readout) readout.textContent = next + '%'
  for (const btn of container.querySelectorAll('.opacity-preset[data-opacity]')) {
    btn.setAttribute('aria-pressed', String(Number(btn.dataset.opacity) === next))
  }
}
applyOpacity(savedOpacity)
let view = {}
let flags = {busy:false,autostart:false}
let tab = 'quota'
let historyRange = '30'
let activityRange = 'day'
let projectFilter = ''
let folderInput = ''
let folderStatus = ''
const selectedAccounts = new Map()
const savedAgyAccount = localStorage.getItem('usage-ball.agy-account')
if (savedAgyAccount) selectedAccounts.set('agy', savedAgyAccount)
let error = ''
let serial = 0
let changing = false
let current = {}
let startupSaving = false

function preferredBucket() { return view.buckets?.[prefs.group] ?? view.buckets?.[0] }
function control(action, label, text, state) {
  return '<button type="button" data-action="'+action+'" class="control" title="'+safe(label)+'" aria-label="'+safe(label)+'"'+
    (state === undefined ? '' : ' aria-pressed="'+state+'"')+'>'+text+'</button>'
}
function isLowQuota(n) { return Number.isFinite(n) && n >= 0 && n <= 1 }
function quotaRow(label, q) {
  const n = q?.disabled ? null : q?.remaining
  const low = isLowQuota(n) ? 'low' : ''
  return '<div class="window-quota"><div class="quota-meta"><span>'+label+'</span><small class="reset">'+
    (q?.disabled ? '停用' : '重置 '+time(q?.resetsAt))+'</small></div><strong>'+(q?.disabled?'—':safe(pct(n)))+
    '</strong><div class="track'+(low ? ' is-low' : '')+'" role="meter" aria-label="'+label+'" aria-valuemin="0" aria-valuemax="100"'+
    (n == null ? '' : ' aria-valuenow="'+n+'"')+'><i class="'+low+'" style="width:'+(n??0)+'%"></i></div></div>'
}
function stats(items) {
  return '<div class="metrics">'+items.map(([label,value,title]) =>
    '<div class="metric"'+(title?' title="'+safe(title)+'"':'')+'><span>'+safe(label)+'</span><strong>'+safe(value)+'</strong></div>').join('')+'</div>'
}
const dayKey = (d) => [d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-')
function lastDays(count, end = today()) {
  return Array.from({length:count}, (_,i) => {
    const day = new Date(end.getFullYear(),end.getMonth(),end.getDate()-count+i+1,12)
    const id = dayKey(day)
    return {id, day, n:view.days?.[id]?.tokens??0, recorded:Boolean(view.days?.[id]?.rows)}
  })
}
function naturalWeeks(count) {
  const sunday = today()
  sunday.setDate(sunday.getDate() + (7 - sunday.getDay()) % 7)
  const days = lastDays(count * 7, sunday)
  return Array.from({length:count}, (_,i) => {
    const week = days.slice(i * 7, i * 7 + 7)
    return {
      id:week[0].id+' 至 '+week[6].id,
      day:week[0].day,
      n:week.reduce((sum,d)=>sum+d.n,0),
      recorded:week.some(d=>d.recorded),
    }
  })
}
function activityLabel(d) {
  return d.id+' · '+(d.recorded ? full(d.n)+' Token' : '无本机记录')
}
function heatmap() {
  const weekly = activityRange === 'week'
  const dates = weekly ? naturalWeeks(13) : lastDays(40*7)
  const max = Math.max(1, ...dates.map(d => d.n))
  const cells = dates.map(d => {
    const level = d.n === 0 ? 0 : Math.max(1,Math.ceil(4*Math.sqrt(d.n/max)))
    return '<span class="cell level-'+level+'" title="'+safe(activityLabel(d))+'"></span>'
  }).join('')
  const lastMonth = dates.at(-1).day.getMonth()
  const months = Array.from({length:8},(_,i)=>((lastMonth+i-7+12)%12+1)+'月')
  const labels = weekly
    ? dates.filter((_,i)=>i%3===0).map(d=>dayKey(d.day).slice(5))
    : months
  return '<section class="glass activity"><div class="section-title"><h2>Token 活动</h2><div class="activity-switch" role="group" aria-label="统计周期">'+
    [['day','每天'],['week','每周']].map(([value,label])=>'<button id="activity-'+value+'" class="pill" data-activity="'+value+'" aria-pressed="'+(activityRange===value)+'">'+label+'</button>').join('')+
    '</div></div><div class="heat-layout"><div class="heat-content"><div class="heatmap'+(weekly?' heatmap-week':'')+
    '" role="img" aria-label="'+(weekly?'最近 13 个自然周（周一至周日）的本机 Token':'最近 280 天的每日 Token')+'">'+cells+
    '</div><div class="months">'+labels.map(x=>'<span>'+x+'</span>').join('')+'</div></div><div class="legend" aria-hidden="true"><span>多</span>'+
    [4,3,2,1,0].map(n=>'<i class="cell level-'+n+'"></i>').join('')+'<span>少</span></div></div></section>'
}
function recordedCoverage() {
  if (!view.identity) return ''
  const {firstRecordedDay:first,lastRecordedDay:last,recordedDays:days,coverageNote} = view
  const message = days > 0
    ? '本机已归属记录覆盖 '+first+' 至 '+last+'，共 '+days+' 天。本周按账号汇总（周一至周日）。'
    : '暂无可归属到此账号的本机 Token 记录。本周按账号汇总（周一至周日）。'
  return '<p class="hint coverage">'+safe(message+(coverageNote ? ' '+coverageNote : ''))+'</p>'
}
function tokenMetric(stat, id) {
  if (!id || !view.recordedDays) return '—'
  return stat?.rows > 0 ? short(stat.tokens) : '0'
}
function tokenTitle(stat, id) {
  if (!id || !view.recordedDays) return '暂无可归属到当前账号的本机记录'
  return (stat?.rows > 0 ? full(stat.tokens) : '0') + ' Token · 本机已归属记录'
}
function costMetric(stat, id) {
  if (!id || stat?.cost == null) return '—'
  return 'US$'+money.format(stat.cost)+'*'
}
function costTitle(stat, id) {
  if (!id || stat?.cost == null) return '暂无可按公开单价估算的记录'
  return '按各模型公开单价估算，已计价 '+full(stat.priced)+' / '+full(stat.rows)+' 条记录'
}
function quotaSample() {
  if (!view.quotaAt) return '—'
  return time(view.quotaAt)+(view.quotaCorrected?' · 已校正':'')
}
const tips = new Map()
function infoTip(id, label, lines) {
  const clean = lines.filter(Boolean)
  tips.set(id, clean)
  return '<button type="button" class="info-tip" data-tip="'+safe(id)+'" aria-label="'+safe(label)+'" aria-expanded="false">i</button>'
}
const profileNames = { terminal: '终端', desktop: '桌面', default: '默认' }
function profileBadges(profiles) {
  if (!profiles?.length) return ''
  return '<span class="profile-badges">' +
    profiles.map(p => '<span class="profile-badge ' + safe(p) + '">' + safe(profileNames[p] ?? p) + '</span>').join('') +
    '</span>'
}
function agyLoginButtons() {
  if (prefs.agent !== 'agy') return ''
  const ap = view.agyProfiles
  const missing = []
  if (!ap?.terminal) missing.push(['terminal', '登录终端账号'])
  if (!ap?.desktop) missing.push(['desktop', '登录桌面账号'])
  if (!missing.length) return ''
  return '<div class="profile-login-row">' +
    missing.map(([p, label]) => '<button type="button" class="profile-login-btn ' + p + '" data-action="agy-login" data-profile="' + p + '">' + label + '</button>').join('') +
    '<span class="hint">点击将打开终端运行 agy login，请在浏览器中选择账号，完成后点击立即同步。</span></div>'
}
function maskEmail(label) {
  const at = label.indexOf('@')
  if (at <= 0) return label
  const local = label.slice(0, at)
  const domain = label.slice(at + 1)
  if (local.length > 5) return local.slice(0, 3) + '•••' + local.slice(-2) + '@' + domain
  if (local.length > 2) return local[0] + '•••' + local.slice(-1) + '@' + domain
  return '•••@' + domain
}
function formatPlan(plan) {
  const text = plan?.trim()
  if (!text) return '—'
  return /^[a-z][a-z0-9 _-]*$/.test(text) ? text[0].toUpperCase() + text.slice(1) : text
}
function accountLabel(account) {
  if (!account) return ''
  const label = account.label || account.key || ''
  return hideEmail && label.includes('@') ? maskEmail(label) : label
}
function membershipCard() {
  const identity = view.identity
  const signedOutLabel = prefs.agent === 'claude' || (prefs.agent === 'codex' && view.state === 'signed-out')
  const account = accountLabel(identity) || (signedOutLabel ? '未登录' : '—')
  const eye=identity?.label?.includes('@')?control('email',hideEmail?'显示邮箱':'隐藏邮箱',icon(hideEmail?'hidden':'eye'),!hideEmail):''
  const plan = formatPlan(identity?.plan)
  const expiry = identity?.planExpiresOn
  const dateValue = expiry ? '<time datetime="'+safe(expiry)+'">'+safe(expiry)+'</time>' : '—'
  return '<section class="glass membership" aria-labelledby="membership-title">'+
    '<header class="membership-head"><h2 id="membership-title">会员卡片</h2>'+accountPicker()+'</header>'+
    '<dl><div class="member-account"><dt>账号</dt><dd title="'+safe(account)+'"><span>'+safe(account)+'</span>'+profileBadges(identity?.profiles)+eye+'</dd></div>'+
    '<div class="member-plan"><dt>会员套餐</dt><dd title="'+safe(plan)+'">'+safe(plan)+'</dd></div>'+
    '<div class="member-date"><dt>套餐到期</dt><dd>'+dateValue+'</dd></div></dl>'+
    (view.historical?'<p class="hint cached-quota">'+(view.quotaEstimated?'推算已重置（非实时官方）· ':'历史额度 · ')+(view.quotaAt?'上次同步 '+safe(quotaSample()):'暂无同步记录')+'</p>':'')+
    agyLoginButtons()+'</section>'
}
function overview() {
  if (prefs.agent === 'claude') return '<section class="glass empty"><h2>Claude</h2><p>未登录 · 暂无额度数据</p></section>'
  const provider = agents.find(a=>a[0]===prefs.agent)
  const groupIdx = view.buckets?.[prefs.group] ? prefs.group : 0
  const quota = preferredBucket()
  const id = view.identity
  const agy = prefs.agent === 'agy'
  const groups = agy && view.buckets?.length > 0
    ? picker('group', '额度组', view.buckets.map((g,i)=>[String(i),g.name]),String(prefs.group)) : ''
  const detailLines = []
  if (agy) {
    const win = view.quotaWindows?.[groupIdx]
    const gName = quota?.name || '当前额度组'
    detailLines.push(win?.usage?.rows
      ? gName+'，'+full(win.usage.tokens)+' Token，'+time(win.start)+' 至 '+time(win.through)+'（起点按重置时间回推七天）'
      : gName+'，当前周期暂无本机已归属记录（起点按重置时间回推七天）')
    if (view.historical) {
      detailLines.push(view.quotaEstimated
        ? '此账号已过重置时间，当前显示按本地记录推算的已恢复额度（非实时官方）。'
        : '此账号显示上次同步的快照。')
    }
    if (view.quotaCorrected) detailLines.push('额度同步：'+quotaSample())
  } else {
    detailLines.push(Number.isSafeInteger(id?.resetCount) ? '额度重置 '+full(id.resetCount)+' 次' : '额度重置：—')
    if (view.quotaCorrected) detailLines.push('额度同步：'+quotaSample())
  }
  const quotaInfo = infoTip('quota-detail', safe(provider[1])+' 额度详情', detailLines)
  return '<section class="glass account '+prefs.agent+'"><div class="account-head"><div class="account-title"><h2>'+badge(provider[0])+safe(provider[1])+'</h2>'+quotaInfo+'</div>'+groups+
    '</div><div class="quota-grid">'+
    quotaRow('短期剩余',quota?.short)+quotaRow('周额度剩余',quota?.weekly)+'</div>'+stats([
      ['今天 Token',tokenMetric(view.today,id),tokenTitle(view.today,id)],
      ['本周 Token',tokenMetric(view.week,id),tokenTitle(view.week,id)],
      ['30 天 Token',tokenMetric(view.last30,id),tokenTitle(view.last30,id)],
      ['累计 Token',tokenMetric(view.total,id),tokenTitle(view.total,id)],
      ['今天成本估算',costMetric(view.today,id),costTitle(view.today,id)],
      ['30 天成本估算',costMetric(view.last30,id),costTitle(view.last30,id)],
    ])+'<p class="hint">'+costNote+'</p>'+recordedCoverage()+'</section>'+heatmap()
}

function history() {
  const agy = prefs.agent === 'agy'
  const rows = view.history??[]
  const cutoff = historyRange === 'all' || historyRange === 'unassigned' ? 0 : Date.now()/1000 - Number(historyRange)*86400
  const selected = historyRange === 'unassigned' ? (view.unassignedHistory??[]) : rows.filter(r=>r[0]>=cutoff)
  const localRows = selected.map(([ts,model,source,n,usd,project])=>'<tr><td>'+time(ts)+'</td><td title="'+safe(project)+'">'+safe(model||'—')+
    '</td><td>'+safe(sourceNames[source]??source)+'</td><td class="num">'+full(n)+'</td><td class="num">'+(usd==null?'—':'US$'+money.format(usd)+'*')+'</td></tr>').join('')
  const other = view.official?.other
  const otherRow = historyRange === 'unassigned' || !(other>0) ? '' : '<tr class="other"><td>'+time(view.official.at)+
    '</td><td>—</td><td>其他设备（累计差额）</td><td class="num">'+full(other)+'</td><td class="num">—</td></tr>'
  return '<section class="glass list"><div class="section-title"><h2>消耗历史</h2>'+
    picker('history-range','历史范围',[['30','最近 30 天'],['7','最近 7 天'],['all','全部日期'],['unassigned','未归属记录']],historyRange)+'</div>'+
    (view.unassigned?.rows?' <p class="hint">未归属记录 '+full(view.unassigned.rows)+' 条 · '+full(view.unassigned.tokens)+' Token</p>':'')+
    (agy?recordedCoverage():'')+'<p class="hint">'+costNote+'</p>'+
    '<div class="table-wrap"><table><thead><tr><th>时间</th><th>模型</th><th>来源</th><th class="num">Token</th><th class="num">成本估算</th></tr></thead>'+
    '<tbody>'+otherRow+localRows+'</tbody></table>'+(!otherRow&&!localRows?'<p class="list-empty">此范围没有可显示的记录</p>':'')+'</div>'+
    '<small class="hint">每个视图最多显示最近 200 条本机记录。</small></section>'
}

function projectRows() {
  const q=projectFilter.trim().toLowerCase()
  return (view.projects??[]).filter(([path])=>path.toLowerCase().includes(q)).map(([path,source,,tokens,last])=>{
    const name=path.split(/[\\/]/).filter(Boolean).at(-1) || path
    const label=[...new Set(source.split(',').map(value=>value==='session'?'会话':'手动添加'))].join(' · ')
    return '<tr><td><strong>'+safe(name)+'</strong><small title="'+safe(path)+'">'+safe(path)+'</small></td><td>'+safe(label)+
      '</td><td>'+time(last)+'</td><td class="num">'+(last?full(tokens):'—')+'</td></tr>'
  }).join('') || '<tr><td colspan="4" class="list-empty">没有匹配的项目</td></tr>'
}
function projects() {
  return '<section class="glass list"><div class="section-title"><h2>项目快照</h2><label><span class="sr-only">搜索项目</span>'+
    '<input id="project-search" type="search" placeholder="搜索目录" value="'+safe(projectFilter)+'"></label></div>'+
    '<form class="folder-form" id="folder-form"><label class="sr-only" for="folder-path">项目文件夹完整路径</label>'+
    '<input id="folder-path" type="text" required placeholder="输入文件夹完整路径" value="'+safe(folderInput)+'">'+
    '<button type="submit" class="pill">添加文件夹</button></form>'+
    (folderStatus?'<p class="hint" role="status">'+safe(folderStatus)+'</p>':'')+
    '<div class="table-wrap"><table><thead><tr><th>项目目录</th><th>来源</th><th>最近活动</th><th class="num">Token</th></tr></thead>'+
    '<tbody id="project-rows">'+projectRows()+'</tbody></table></div></section>'
}
function expiryRow(item) {
  const rowId = item.agent + '/' + item.key
  const saved = item.manual ?? { mode: 'none', day: null, date: null }
  const draft = expiryDrafts.get(rowId)
  const mode = draft?.mode ?? saved.mode ?? 'none'
  const day = draft?.day ?? (saved.day != null ? String(saved.day) : '1')
  const date = draft?.date ?? saved.date ?? ''
  const name = accountLabel(item) || item.key
  const alias = item.alias ? ' (' + item.alias + ')' : ''
  const agentName = item.agent === 'codex' ? 'Codex' : 'Antigravity'
  const effective = item.apiExpiresOn
    ? '接口 ' + item.apiExpiresOn
    : '显示 ' + (item.resolvedExpiresOn || '—')
  const input = mode === 'monthly'
    ? '<label class="expiry-field"><span>每月</span><input class="expiry-day" type="number" min="1" max="31" value="' + safe(day) + '" aria-label="每月续费日"><span>日</span></label>'
    : mode === 'fixed'
      ? '<label class="expiry-field"><input class="expiry-date" type="date" value="' + safe(date) + '" aria-label="固定到期日期"></label>'
      : '<span class="expiry-none">未设置</span>'
  return '<div class="expiry-row" data-agent="' + safe(item.agent) + '" data-key="' + safe(item.key) + '">' +
    '<div class="expiry-info"><strong>' + badge(item.agent) + safe(agentName) + ' · ' + safe(name + alias) + '</strong>' +
    '<small>' + safe(effective) + '</small></div>' +
    '<div class="expiry-controls">' +
    '<select class="expiry-mode" aria-label="到期模式">' +
    '<option value="monthly"' + (mode === 'monthly' ? ' selected' : '') + '>每月续费</option>' +
    '<option value="fixed"' + (mode === 'fixed' ? ' selected' : '') + '>固定到期</option>' +
    '<option value="none"' + (mode === 'none' ? ' selected' : '') + '>不设置</option>' +
    '</select>' + input +
    '<button type="button" class="pill expiry-save" data-action="save-expiry">保存</button>' +
    '</div></div>'
}
function sync() {
  const official=view.official
  const explanation=official?.other==null
    ? (official?.unscoped ? '有本机记录缺少账号标识，差额暂无数据。' : official && official.local>official.total ? '本机记录高于官方汇总，差额暂无数据。' : prefs.agent==='agy'?'AGY CLI 仅返回额度，暂无官方 Token 总数。':'等待可比较的官方汇总。')
    : '其他设备为官方累计 Token 减去同步时同账号的本机累计 Token。'
  const items=[
    ['本机记录',view.localAt ? time(view.localAt)+(view.localSourceErrors?' · '+view.localSourceErrors+' 个来源待重试':''):'等待扫描'],
    ['上次成功',quotaSample()],['最近尝试',time(view.attemptedAt)],
  ]
  const expiryList = (flags.expiryAccounts ?? []).map(expiryRow).join('')
  return '<section class="glass sync"><div class="section-title"><h2>同步设置</h2><button data-action="sync" '+(flags.busy?'disabled':'')+
    '>'+(flags.busy?'同步中…':'立即同步')+'</button></div>'+
    '<div class="setup sync-schedule">'+
    picker('sync-minutes','同步间隔',[1,5,15,60,180,360,720,1440].map(m=>[String(m),m<60?m+' 分钟':m===1440?'每天':m/60+' 小时']),String(prefs.syncMinutes))+
    picker('time-zone','时区',zones,prefs.timeZone)+
    '<label class="switch"><input type="checkbox" role="switch" id="sync-on-start" '+(prefs.syncOnStart?'checked':'')+
    '><span>启动时同步</span></label></div>'+
    '<label class="setup startup-setting" for="startup"><span>开机启动</span><input type="checkbox" role="switch" id="startup" '+
    (flags.autostart?'checked ':'')+(startupSaving?'disabled':'')+'></label>'+
    '<label class="setup" for="expanded-dock"><span>二三档边框吸附</span><input type="checkbox" role="switch" id="expanded-dock" '+(expandedDock?'checked':'')+'></label>'+
    '<div class="expiry-section"><h3>账号到期 / 续费</h3>'+
    '<p class="hint">接口读不到到期时用手动设置；接口读得到时以接口为准。每月续费过日自动顺延到下月。</p>'+
    (expiryStatus?'<p class="hint expiry-status" role="status">'+safe(expiryStatus)+'</p>':'')+
    '<div class="expiry-list">'+(expiryList||'<p class="hint">暂无已识别账号</p>')+'</div></div>'+
    '<p class="status-line"><i class="status-dot '+(view.state==='online'?'green':'')+'"></i>'+
    safe(states[view.state]??states.pending)+'</p><dl>'+items.map(([label,value])=>'<div><dt>'+label+'</dt><dd>'+safe(value)+'</dd></div>').join('')+'</dl>'+
    (prefs.agent==='agy'?'':'<h3>官方 Token 汇总</h3>'+stats([['今天 · UTC',short(official?.today)],['30 天 · UTC',short(official?.last30)],
      ['累计',short(official?.total),full(official?.total)],['其他设备',short(official?.other),full(official?.other)]]))+
    '<p class="hint">'+safe(explanation)+'</p></section>'
}
function body() {
  if (tab==='sync') return sync()
  if (prefs.agent === 'claude') return overview()
  return ({quota:overview,history,projects})[tab]()
}

const icons={
  eye:'M2 12Q12 -4 22 12Q12 28 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  hidden:'M3 3l18 18M9 5Q16 3 22 12l-3 4M5 8l-3 4q6 10 14 6M9 10a3 3 0 0 0 5 5',
  dark:'M20 14A8.6 8.6 0 0 1 10 4a8.5 8.5 0 1 0 10 10Z',
  light:'M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.4 1.4m11.2 11.2L19 19M5 19l1.4-1.4M17.6 6.4L19 5M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0',
  pin:'M7 3h10l-1 3v5l3 4H5l3-4V6zM12 15v7',
  close:'M6 6l12 12M6 18L18 6',
  collapse:'M6 15l6-6 6 6',
  down:'M6 10l6 6 6-6',
  sync:'M20 10a8 8 0 0 0-14-3L4 10m0-6v6h6m-6 4a8 8 0 0 0 14 3l2-3m0 6v-6h-6',
}
const icon=name=>'<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="'+icons[name]+'"/></svg>'
function countdown(reset) {
  const seconds=reset-Date.now()/1000
  if(!(seconds>0)) return '—'
  if(seconds<=60)return Math.ceil(seconds)+'秒'
  const m=Math.ceil(seconds/60), h=Math.floor(m/60)
  if(h>=24) return Math.floor(h/24)+'天'+h%24+'小时'
  return (h?h+'小时':'')+m%60+'分'
}
function ring(key,q,orb=false) {
  const n=q?.disabled?null:q?.remaining
  const value=Number.isFinite(n)?Math.min(100,Math.max(0,n)):null
  const arc=(length,cls)=>'<circle class="'+cls+'" cx="40" cy="40" r="36" pathLength="100" stroke-dasharray="'+length+' 100"/>'
  return '<span class="meter '+key+'"><svg viewBox="0 0 80 80" aria-hidden="true">'+
    arc(100,'rail')+(value===null?'':arc(value,'progress')+(isLowQuota(n)?arc(Math.max(1.8,Math.min(4,value)),'low') :''))+
    '</svg>'+(orb?'<strong>'+safe(pct(value))+'</strong>':badge(key))+'</span>'+
    (orb?'':'<strong>'+safe(pct(value))+'</strong><small data-reset="'+(value===null?0:q.resetsAt||0)+'">'+(value===null?'—':countdown(q.resetsAt))+'</small>')
}
function renderMeters(){
  const bucket=key=>{
    const data=current[key]
    if(!data?.identity || key==='claude') return null
    return data.buckets?.[key===prefs.agent?prefs.group:0]??data.buckets?.[0]
  }
  const q=bucket(prefs.agent)
  const orb=container.querySelector('.orb')
  orb.innerHTML=ring(prefs.agent,q?.weekly?.remaining==null?q?.short:q.weekly,true)
  orb.setAttribute('aria-label','展开胶囊')
  const strip=container.querySelector('.strip')
  strip.innerHTML=agents.map(([key,name])=>'<button class="pair" data-agent="'+key+'" aria-label="'+name+'" aria-pressed="'+(key===prefs.agent)+'">'+
    ['short','weekly'].map(kind=>'<span class="slot">'+ring(key,bucket(key)?.[kind])+'</span>').join('')+'</button>').join('')
}
function refreshCountdowns() {
  for(const item of container.querySelectorAll('[data-reset]')) {
    const next=countdown(Number(item.dataset.reset))
    if(item.textContent!==next) item.textContent=next
  }
}
setInterval(()=>{
  if(surface.level>0) refreshCountdowns()
},1000)

const lists=new Map()
function picker(id,label,items,value,extra='') {
  lists.set(id,{label,items,value})
  const selected=items.find(([k])=>k===value)??items[0]
  return '<div class="select"><span>'+label+'</span>'+extra+'<button class="select-trigger" aria-haspopup="listbox" aria-expanded="false" id="'+id+'" data-picker="'+id+'"><span>'+
    safe(selected[1])+'</span>'+icon('down')+'</button></div>'
}
function accountPicker(agent=prefs.agent) {
  if(agent==='claude') return ''
  const help=infoTip('account-help','查看账号说明',['同步会刷新终端与桌面配置，并保留当前选择'])
  const detail=agent===prefs.agent?view:current[agent]
  const accounts=detail?.accounts??[]
  if(agent==='agy') {
    const rank=a=>(a.profiles?.includes('terminal')?0:4)+(a.profiles?.includes('desktop')?0:2)
    const sorted=[...accounts].sort((a,b)=>rank(a)-rank(b)||accountLabel(a).localeCompare(accountLabel(b)))
    const selected=detail?.identity?.key??''
    const items=sorted.length
      ? sorted.map(a=>[a.key,accountLabel(a),a.profiles])
      : [['','暂无账号 · 请先同步',[]]]
    return picker('account-picker','查看账号',items,selected,help)
  }
  const id=detail?.currentAccount
  const logged=accounts.find(a=>a.key===id)??current[agent]?.identity
  const selected=detail?.historical?detail.identity.key:''
  return picker('account-picker','查看账号',[
    ['',logged?'当前登录账号':'当前登录账号 · 待确认'],
    ...accounts.filter(a=>a.key!==id).map(a=>[a.key,accountLabel(a)])
  ],selected,help)
}
let activePicker,activeTip,skipBlank=false, pressing=false, deferredRender=false
function closePopover() {
  if(!activeTip) return
  container.querySelector('[data-tip="'+activeTip+'"]')?.setAttribute('aria-expanded','false')
  activeTip=null
  popover.hidden=true
  popover.replaceChildren()
}
function openPopover(button) {
  const id=button.dataset.tip
  const lines=tips.get(id)
  if(!lines?.length) return
  closePicker()
  if(activeTip===id && !popover.hidden) return
  closePopover()
  activeTip=id
  button.setAttribute('aria-expanded','true')
  popover.innerHTML=lines.map(line=>'<p>'+safe(line)+'</p>').join('')
  popover.hidden=false
  const r=button.getBoundingClientRect()
  const w=popover.offsetWidth, h=popover.offsetHeight
  const left=Math.max(12,Math.min(innerWidth-w-12,r.left+r.width/2-w/2))
  const top=(r.bottom+h+14<innerHeight)?r.bottom+8:Math.max(12,r.top-h-8)
  popover.style.left=left+'px'
  popover.style.top=top+'px'
}
function closePicker() {
  if(!activePicker) return
  document.getElementById(activePicker)?.setAttribute('aria-expanded','false')
  activePicker=null
  menu.hidden=true
  menu.replaceChildren()
  if(deferredRender&&!pressing)endPress()
}
function openPicker(button) {
  closePopover()
  if(activePicker===button.id){closePicker();return}
  closePicker()
  activePicker=button.id
  button.setAttribute('aria-expanded','true')
  const {items,label,value}=lists.get(activePicker)
  menu.setAttribute('aria-label',label)
  menu.innerHTML=items.map(([key,text,profiles])=>'<button role="option" aria-selected="'+(key===value)+'" data-value="'+safe(key)+'"><span class="picker-label">'+safe(text)+'</span>'+profileBadges(profiles)+'</button>').join('')
  menu.hidden=false
  const r=button.getBoundingClientRect()
  menu.style.minWidth=Math.max(160,r.width)+'px'
  menu.style.left=Math.max(12,Math.min(innerWidth-12,r.right)-menu.offsetWidth)+'px'
  menu.style.top=(r.bottom+menu.offsetHeight+14<innerHeight?r.bottom+6:Math.max(12,r.top-menu.offsetHeight-6))+'px'
  menu.querySelector('[aria-selected=true]')?.focus({preventScroll:true})
}
function render() {
  // Keep both the menu and its anchor intact during live updates.
  if(activePicker || gesture){deferredRender=true;return}
  // A live update must not replace the pressed button before its click fires.
  if(pressing){deferredRender=true;return}
  document.documentElement.dataset.theme=prefs.theme
  renderMeters()
  if(!panel()) return
  const previous=container.querySelector('.body')
  const scroll=previous?.scrollTop??0, tableScroll=container.querySelector('.table-wrap')?.scrollTop??0
  const focused=document.activeElement
  const textPosition=focused instanceof HTMLInputElement?[focused.selectionStart,focused.selectionEnd]:null
  const dark=prefs.theme==='dark'
  const bgOpacity=applyOpacity(prefs.opacity)
  closePopover()
  const main=container.querySelector('.panel')
  main.innerHTML='<header class="titlebar"><h1 class="brand-lockup" aria-label="UsageBall"><img class="brand-mark" src="'+brandLogo+'" alt="" width="24" height="24" draggable="false"><span class="brand-wordmark">UsageBall</span></h1><div class="controls">'+
    control('theme',dark?'切换浅色主题':'切换深色主题',icon(dark?'light':'dark'))+
    '<button data-action="sync" '+(flags.busy?'disabled':'')+'>'+icon('sync')+(flags.busy?'同步中…':'立即同步')+'</button>'+
    control('pin',prefs.pinned?'取消置顶':'置顶',icon('pin')+(prefs.pinned?'已置顶':'置顶'),prefs.pinned)+
    control('collapse','收起为胶囊',icon('collapse'))+control('close','收起到圆球',icon('close'))+
    '</div></header><div class="inset"></div><div class="opacity-strip"><div class="opacity-bar" role="group" aria-label="背景透明度"><label class="opacity-label" for="bg-opacity">透明度</label><input id="bg-opacity" type="range" min="40" max="100" step="1" value="'+bgOpacity+'" aria-label="背景透明度"><span class="opacity-value">'+bgOpacity+'%</span><div class="opacity-presets">'+[40,60,80,100].map(v=>'<button type="button" class="opacity-preset" data-opacity="'+v+'" aria-pressed="'+(bgOpacity===v)+'" aria-label="'+v+'%">'+v+'</button>').join('')+'</div></div></div><nav aria-label="面板导航">'+
    tabs.map(([key,label])=>'<button data-tab="'+key+'" '+(tab===key?'aria-current="page"':'')+'>'+label+'</button>').join('')+
    '<span class="provider">'+badge(prefs.agent)+agents.find(a=>a[0]===prefs.agent)[1]+'</span></nav>'+
    '<div class="body">'+membershipCard()+body()+'</div><footer><span>上次成功同步 '+safe(quotaSample())+
    '</span><span role="status">'+safe(error||(flags.busy?'同步中…':states[view.state]??'等待同步'))+'</span></footer>'
  const bodyEl=main.querySelector('.body')
  bodyEl.scrollTop=scroll
  bodyEl.addEventListener('scroll',closePopover,{passive:true})
  const wrap=main.querySelector('.table-wrap')
  if(wrap)wrap.scrollTop=tableScroll
  const target=focused.id&&document.getElementById(focused.id)
  if(target) {
    target.focus({preventScroll:true})
    if(textPosition?.[0]!=null)target.setSelectionRange(...textPosition)
  }
}

async function load() {
  if(!native||changing) return
  const request=++serial, fullView=panel()
  const fetchData=account=>invoke('dashboard',{account,agyAccount:selectedAccounts.get('agy')??null,detailed:fullView})
  try {
    const result=await fetchData(selectedAccounts.get(prefs.agent)??null)
    if(request!==serial||changing)return
    prefs=result.settings
    applyOpacity(prefs.opacity)
    current=Object.fromEntries(agents.map(([key],i)=>[key,result.current[i]]))
    if(fullView||!view.identity)view=result.view
    if(startupSaving)result.autostart=flags.autostart
    flags=result
    error=''
  }catch(e){flags.busy=false;error='读取用量记录失败';console.error(e)}
  render()
}
async function update(change) {
  if(changing)return
  changing=true
  serial++
  if(change.agent && change.agent!==prefs.agent){view={}}
  prefs={...prefs,...change}
  render()
  try {if(native)await invoke('preferences',{theme:prefs.theme,agent:prefs.agent,group:prefs.group,pinned:prefs.pinned,opacity:clampOpacity(prefs.opacity)})}
  catch {error='保存设置失败'}
  finally {changing=false}
  await load()
}


let gesture=null, dragged=false
const surface=mount(container,native?progress=>invoke('stage',{progress,expandedDock}):null)
const drop=mountDrop(container,surface,native?(menu,reveal)=>invoke('stage',{progress:0,menu,reveal}):null)
const resizing=installResize(container,surface,()=>!drop.active&&!gesture&&!activePicker,
  async request=>native?invoke('resize_surface',request):{width:request.size[0],height:request.size[1]})
const menu=container.querySelector('.picker')
const popover=document.createElement('div')
popover.className='popover'
popover.setAttribute('role','tooltip')
popover.hidden=true
container.append(popover)
function go(level) {
  if(drop.active){void drop.close().then(()=>go(level));return}
  delete container.dataset.edge
  closePicker()
  closePopover()
  if(level===surface.level)return
  surface.go(level)
  if(level>0) refreshCountdowns()
  if(level===2) {
    render()
  }
}
container.addEventListener('settled',()=>{
  if(panel())void load()
})
const scrollTop=()=> {const body=container.querySelector('.body');if(body)body.scrollTop=0}
async function schedule(minutes=prefs.syncMinutes,onStart=prefs.syncOnStart,timeZone=prefs.timeZone) {
  try {
    if(native)await invoke('sync_settings',{minutes,onStart,timeZone})
    await load()
  }catch{error='保存同步设置失败';render()}
}
async function choose(id,value) {
  closePicker()
  if(id==='group')await update({group:Number(value)})
  if(id==='account-picker'){
    selectedAccounts.set(prefs.agent,value)
    if(prefs.agent==='agy'){
      if(value)localStorage.setItem('usage-ball.agy-account',value)
      else localStorage.removeItem('usage-ball.agy-account')
    }
    historyRange='30'
    await load()
    scrollTop()
  }
  if(id==='history-range'){historyRange=value;render()}
  if(id==='sync-minutes')await schedule(Number(value))
  if(id==='time-zone')await schedule(undefined,undefined,value)
}
window.addEventListener('pointerdown',ev=>{
  skipBlank=false
  pressing=ev.button===0 && Boolean(ev.target.closest('button'))
  if(activeTip && !ev.target.closest('.popover,[data-tip]')) closePopover()
  if(activePicker&&!ev.target.closest('.picker,[data-picker]')) {
    skipBlank=!ev.target.closest('button,input')
    closePicker()
    ev.stopPropagation()
    if(skipBlank)ev.preventDefault()
  }
},true)
window.addEventListener('keydown',ev=>{
  if(drop.active) {
    if(ev.key==='Escape')void drop.close()
    if(['ArrowLeft','ArrowRight','Tab'].includes(ev.key)) {
      ev.preventDefault()
      const items=[...container.querySelectorAll('[data-command]')]
      const dir=ev.shiftKey||ev.key==='ArrowLeft'?-1:1
      items[(items.indexOf(document.activeElement)+dir+items.length)%items.length].focus()
    }
    return
  }
  if(resizing())return
  if(activePicker) {
    if(ev.key==='Escape'||ev.key==='Tab') {closePicker();return}
    if(['ArrowDown','ArrowUp'].includes(ev.key)) {
      ev.preventDefault()
      const items=Array.from(menu.children)
      items[(items.indexOf(document.activeElement)+(ev.key==='ArrowDown'?1:-1)+items.length)%items.length].focus()
    }
  }else if(ev.key==='Escape'&&activeTip){closePopover()}else if(ev.key==='Escape'&&surface.level>0)go(surface.level-1)
})
container.addEventListener('click',async ev=>{
  if(skipBlank){skipBlank=false;if(!ev.target.closest('button'))return}
  if(dragged&&ev.detail)return
  const button=ev.target.closest('button')
  if(drop.active) {
    const cmd=button?.dataset.command
    if(cmd==='theme')void update({theme:prefs.theme==='dark'?'light':'dark'})
    if(cmd==='time-zone')return cycleZone()
    if(cmd==='expanded-dock')return setExpandedDock(!expandedDock)
    await drop.close()
    if(cmd==='quit'&&native)await invoke('quit_ball')
    if(cmd==='sync-settings')action(cmd)
    if(cmd==='sync')await syncNow()
    return
  }
  if(resizing())return
  if(surface.level===1){
    const x=ev.detail?ev.clientX:button?.getBoundingClientRect().x+button?.offsetWidth/2
    go(x<surface.width/4||x>3*surface.width/4?0:2)
    return
  }
  if(!button)return
  const d=button.dataset
  if(d.tip){if(activeTip===d.tip)closePopover();else openPopover(button);return}
  if(d.picker){openPicker(button);return}
  if(d.value!==undefined){await choose(activePicker,d.value);return}
  if(d.agent){
    if(!panel()){go(2);return}
    if(prefs.agent===d.agent)return
    projectFilter=folderInput=folderStatus=''
    historyRange='30'
    await update({agent:d.agent,group:0})
    scrollTop()
  }
  if(d.tab){tab=d.tab;render();scrollTop()}
  if(d.activity){activityRange=d.activity;render()}
  if(d.opacity){const next=applyOpacity(d.opacity);syncOpacityUi(next);await update({opacity:next});return}
  switch(d.action) {
    case 'email':
      hideEmail=!hideEmail
      localStorage.setItem('usage-ball.hide-email',String(hideEmail))
      render()
      break
    case 'expand':go(1);break
    case 'collapse':go(1);break
    case 'close':go(0);break
    case 'theme':await update({theme:prefs.theme==='dark'?'light':'dark'});break
    case 'pin':await update({pinned:!prefs.pinned});break
    case 'sync':await syncNow();break
    case 'save-expiry':{
      const row=button.closest('.expiry-row')
      if(!row||!native)break
      const agent=row.dataset.agent, key=row.dataset.key
      const mode=row.querySelector('.expiry-mode')?.value??'none'
      const dayEl=row.querySelector('.expiry-day')
      const dateEl=row.querySelector('.expiry-date')
      const day=dayEl?Number(dayEl.value):null
      const date=dateEl?dateEl.value:null
      try {
        await invoke('save_account_expiry',{agent,key,mode,day:Number.isFinite(day)?day:null,date})
        expiryDrafts.delete(agent+'/'+key)
        expiryStatus='已保存到期设置'
        await load()
      } catch(e) {
        expiryStatus=String(e)
        render()
      }
      break
    }
    case 'agy-login':
      if (native && d.profile) {
        try {
          await invoke('agy_login_profile', { profile: d.profile })
          error = ''
        } catch (e) {
          error = typeof e === 'string' ? e : '无法打开登录终端'
          render()
        }
      }
      break
  }
})
async function syncNow() {
  if(!native)return
  try {
    flags.busy=true
    render()
    await invoke('refresh_quota')
    await load()
  } catch {flags.busy=false;error='发起同步失败';render()}
}
container.addEventListener('change',async ev=>{
  const el=ev.target
  if(el.id==='bg-opacity'){await update({opacity:applyOpacity(el.value)});return}
  if(el.id==='expanded-dock')return setExpandedDock(el.checked)
  if(el.id==='sync-on-start')await schedule(prefs.syncMinutes,el.checked)
  if(el.classList.contains('expiry-mode')){
    const row=el.closest('.expiry-row')
    if(row){
      const id=row.dataset.agent+'/'+row.dataset.key
      const prev=expiryDrafts.get(id)??{}
      expiryDrafts.set(id,{
        mode:el.value,
        day:row.querySelector('.expiry-day')?.value??prev.day??'1',
        date:row.querySelector('.expiry-date')?.value??prev.date??''
      })
      expiryStatus=''
      render()
    }
    return
  }
  if(el.id==='startup'&&native) {
    startupSaving=true
    el.disabled=true
    try {flags.autostart=await invoke('startup',{enabled:el.checked});error=''}
    catch{error='无法更改开机启动设置'}
    finally {startupSaving=false;serial++;render()}
  }
})

container.addEventListener('submit', async (ev)=>{
  if (ev.target.id !== 'folder-form') return
  ev.preventDefault()
  if (!native) return
  try {
    await invoke('add_project_folder',{folder:folderInput})
    folderStatus='已添加文件夹'
    folderInput=''
    projectFilter=''
    await load()
  } catch (e) {
    folderStatus=String(e)
    render()
  }
})
container.addEventListener('input',(ev)=>{
  if (ev.target.id==='bg-opacity') {
    syncOpacityUi(applyOpacity(ev.target.value))
  }
  if (ev.target.id==='project-search') {
    projectFilter=ev.target.value
    document.querySelector('#project-rows').innerHTML=projectRows()
  }
  if (ev.target.id==='folder-path') folderInput=ev.target.value
  if (ev.target.classList.contains('expiry-day') || ev.target.classList.contains('expiry-date')) {
    const row=ev.target.closest('.expiry-row')
    if(row){
      const id=row.dataset.agent+'/'+row.dataset.key
      const prev=expiryDrafts.get(id)??{mode:row.querySelector('.expiry-mode')?.value??'monthly'}
      if(ev.target.classList.contains('expiry-day')) prev.day=ev.target.value
      else prev.date=ev.target.value
      expiryDrafts.set(id,prev)
    }
  }
})

container.addEventListener('pointerdown',ev=>{
  dragged=false
  gesture=null
  if(!native||drop.active||resizing()||ev.button!==0||surface.level<0||activePicker||!container.hasAttribute('data-rest'))return
  if(!ev.target.closest('.orb,.strip,.titlebar')||ev.target.closest('.controls'))return
  gesture={id:ev.pointerId,x:ev.clientX,y:ev.clientY}
})
window.addEventListener('pointermove',ev=>{
  if(!gesture||gesture.id!==ev.pointerId||!(ev.buttons&1))return
  if(Math.hypot(ev.clientX-gesture.x,ev.clientY-gesture.y)*devicePixelRatio<4)return
  gesture=null
  dragged=true
  endPress()
  void getCurrentWindow().startDragging().catch(console.error)
})
function endPress(){
  gesture=null
  pressing=false
  if(deferredRender&&!activePicker){
    deferredRender=false
    setTimeout(render,0)
  }
}
for(const type of ['pointerup','pointercancel','blur'])window.addEventListener(type,endPress)
container.addEventListener('pointerover',ev=>{
  const tipBtn=ev.target.closest('[data-tip]')
  if(tipBtn && !activePicker && !gesture) openPopover(tipBtn)
})
container.addEventListener('pointerout',ev=>{
  const tipBtn=ev.target.closest('[data-tip]')
  if(tipBtn && !ev.relatedTarget?.closest?.('.popover,[data-tip]')) closePopover()
})
container.addEventListener('focusin',ev=>{
  const tipBtn=ev.target.closest('[data-tip]')
  if(tipBtn && !activePicker) openPopover(tipBtn)
})
container.addEventListener('focusout',ev=>{
  if(activeTip && !ev.relatedTarget?.closest?.('.popover,[data-tip]')) closePopover()
})
window.addEventListener('contextmenu',ev=>{
  ev.preventDefault()
  closePicker()
  if(drop.active){void drop.close();return}
  if(resizing()||gesture||surface.level<0||!container.hasAttribute('data-rest'))return
  delete container.dataset.edge
  void drop.open([
    ['sync',icon('sync')+'立即同步'],
    ['sync-settings','同步设置'],['expanded-dock',dockLabel()],
    ['time-zone',zoneLabel()],['theme',prefs.theme==='dark'?icon('light')+'浅色模式':icon('dark')+'深色模式'],
    ['quit','退出']
  ])
})
let dockLevel=0
async function setExpandedDock(enabled){
  expandedDock=enabled
  localStorage.setItem('usage-ball.expanded-dock',String(enabled))
  const toggle=container.querySelector('#expanded-dock')
  if(toggle)toggle.checked=enabled
  const item=container.querySelector('[data-command="expanded-dock"]')
  if(item)item.textContent=dockLabel()
  if(native)await invoke('stage',{progress:surface.level,expandedDock,menu:drop.menuWidth})
}
async function cycleZone(){
  const index=quickZones.findIndex(([id])=>id===prefs.timeZone)
  await schedule(undefined,undefined,quickZones[(index+1)%quickZones.length][0])
  const item=container.querySelector('[data-command="time-zone"]')
  if(item)item.textContent=zoneLabel()
}
function action(name) {
  if(name==='time-zone')return cycleZone()
  if(name==='outside'){closePicker();void drop.close();return}
  if(name==='reveal'&&surface.level<0)go(dockLevel)
  if(name==='tuck'&&surface.level>0&&(!expandedDock||!['top','bottom'].includes(surface.layout.side)))return
  if(name==='tuck'&&surface.level>=0&&!gesture&&!drop.active&&!activePicker&&!resizing()&&container.hasAttribute('data-rest')){
    dockLevel=surface.level
    go(-1)
  }
  if(name==='show')go(panel()?0:2)
  if(name==='restore'&&surface.level<0)go(dockLevel)
  if(name==='close')go(0)
  if(name==='theme')void update({theme:prefs.theme==='dark'?'light':'dark'})
  if(name==='sync-settings'){
    closePicker()
    tab='sync'
    go(2)
    render()
    const field=document.getElementById('sync-minutes')
    field?.scrollIntoView({block:'center'})
    field?.focus({preventScroll:true})
  }
}
if(native) {
  await listen('surface-action',({payload})=>action(payload))
  await listen('surface-layout',({payload})=>surface.place(payload))
  await listen('usage-changed',load)
  surface.place(await invoke('layout',{preferred:preferredSize()}))
} else {
  const [width,height]=preferredSize()
  surface.place({width,height})
}
surface.go(0)
render()
if(native) {
  await load()
  await invoke('web_ready')
  if(window.usageBallVerifyMotion) {
    const steps=[1,2,1,0]
    let ok=true
    for(const step of steps) {
      go(step)
      await new Promise(resolve=>setTimeout(resolve,500))
      ok&&=container.dataset.rest===String(step)
    }
    await invoke('web_ready',{verified:ok})
  }
}
