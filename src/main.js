import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { glass, moveOrb } from './orb.js'
import './style.css'

const container = document.querySelector('#app')
const panel = window.usageBallView === 'panel' || new URLSearchParams(location.search).has('panel')
const native = Boolean(window.__TAURI_INTERNALS__)
if (native && panel) container.style.opacity='0'
const agents = [
  ['codex', 'Codex', '●'],
  ['agy', '反重力', 'Λ'],
  ['claude', 'Claude Code', '✳'],
]
const tabs = [['quota','额度'],['history','消耗历史'],['projects','项目快照'],['sync','同步设置']]
const states = {
  online: '已同步', offline: '离线 · 使用上次同步', missing: '找不到本机 CLI',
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
const cost = (s) => s?.cost == null ? '—' : 'US$' + money.format(s.cost) + (s.priced < s.rows ? ' *' : '')
const agyCostExplanation = '订阅额度没有统一 Token 单价。* 表示按有参考单价的记录换算 API 等值，可能只覆盖部分用量。实际账单以订阅为准。— 表示暂无可估算的记录。'
const time = (seconds) => seconds ? new Date(seconds*1000).toLocaleString('zh-CN', {
  month:'2-digit', day:'2-digit', hour:'2-digit', minute:'2-digit', hour12:false,
}).replaceAll('/','-') : '—'
const pct = (n) => n == null ? '—' : n > 0 && n < 1 ? '<1%' : Math.round(n) + '%'
const metric = (stat, identified) => identified && (prefs.agent !== 'agy' || stat?.rows) ? short(stat?.tokens) : '—'
const badge = (key) => {
  const a = agents.find(([id]) => id === key)
  return '<span class="logo ' + a[0] + '" aria-hidden="true">' + a[2] + '</span>'
}

let prefs = {theme:'dark',agent:'codex',group:0,pinned:true,syncHours:3,syncOnStart:true}
let view = {}
let flags = {busy:false,autostart:false}
let tab = 'quota'
let historyRange = '30'
let activityRange = 'day'
let projectFilter = ''
let folderInput = ''
let folderStatus = ''
const selectedAccounts = new Map()
let lastAgyLogin
let error = ''
let serial = 0
let changing = false
let docked = false
let startupSaving = false

function preferredBucket() { return view.buckets?.[prefs.group] ?? view.buckets?.[0] }
function remaining() {
  const q = preferredBucket()
  return q?.weekly?.remaining ?? q?.short?.remaining
}
function ball() {
  const n = remaining()
  const label = n == null ? (states[view.state] ?? '等待同步') : '剩余 ' + pct(n)
  return '<button data-action="toggle" class="orb" style="--arc:'+ (n??0)*3.6 +
    'deg" title="'+safe(docked?'恢复悬浮球':label+(view.quotaAt?' · '+time(view.quotaAt):''))+
    '" aria-label="'+safe(docked?'恢复悬浮球':label+'，展开或收起用量面板')+
    '">'+glass+'<span class="orb-label-clip"><span class="orb-readout"><span class="orb-ring"></span><strong>'+safe(pct(n))+'</strong></span></span></button>'
}

function control(action, label, text, state) {
  return '<button type="button" data-action="'+action+'" class="control" title="'+safe(label)+'" aria-label="'+safe(label)+'"'+
    (state === undefined ? '' : ' aria-pressed="'+state+'"')+'>'+text+'</button>'
}
function quotaRow(label, q) {
  const n = q?.remaining
  return '<div class="window-quota"><div class="quota-meta"><span>'+label+'</span><small class="reset">'+
    (q?.disabled ? '停用' : '重置 '+time(q?.resetsAt))+'</small></div><strong>'+(q?.disabled?'—':safe(pct(n)))+
    '</strong><div class="track" role="meter" aria-label="'+label+'" aria-valuemin="0" aria-valuemax="100"'+
    (n == null ? '' : ' aria-valuenow="'+n+'"')+'><i style="width:'+(n??0)+'%"></i></div></div>'
}
function stats(items) {
  return '<div class="metrics">'+items.map(([label,value,title]) =>
    '<div class="metric"'+(title?' title="'+safe(title)+'"':'')+'><span>'+safe(label)+'</span><strong>'+safe(value)+'</strong></div>').join('')+'</div>'
}
const dayKey = (d) => [d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-')
function lastDays(count, end = new Date()) {
  return Array.from({length:count}, (_,i) => {
    const day = new Date(end.getFullYear(),end.getMonth(),end.getDate()-count+i+1,12)
    const id = dayKey(day)
    return {id, day, n:view.days?.[id]?.tokens??0, recorded:Boolean(view.days?.[id]?.rows)}
  })
}
function naturalWeeks(count) {
  const sunday = new Date()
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
  const message = days === 1
    ? '本机只有 '+first+' 这一天的记录。'+(view.today?.rows ? '因此今天、30 天和累计相同。' : '')
    : days ? '本机已归属记录覆盖 '+first+' 至 '+last+'，共 '+days+' 天。'
      : '暂无可归属到此账号的本机 Token 记录。'
  return '<p class="hint coverage">'+safe(message+(coverageNote ? ' '+coverageNote : ''))+'</p>'
}
function agyCost(stat) {
  return stat?.cost == null ? '—' : 'US$'+money.format(stat.cost)+' *'
}
function quotaSample() {
  if (!view.quotaAt) return '—'
  return time(view.quotaAt)+(view.quotaCorrected?' · 已校正':'')
}
function weeklySummary() {
  if (prefs.agent !== 'agy') return ''
  const group = preferredBucket()
  const window = view.quotaWindows?.[view.buckets?.[prefs.group] ? prefs.group : 0]
  const period = window?.usage?.rows
    ? '<p class="quota-period"><strong>'+full(window.usage.tokens)+' Token</strong> · '+safe(group.name)+
      ' · '+time(window.start)+' 至 '+time(window.through)+'（从重置时间倒推七天）</p>'
    : ''
  return '<section class="glass weekly-summary" aria-label="本周用量与额度">'+stats([
    ['本周 Token',metric(view.week,view.identity),view.week?.rows ? full(view.week.tokens)+' Token' : '本周无可归属记录'],
    ['周额度剩余',pct(group?.weekly?.remaining),group?.name],
    ['上次额度同步',quotaSample()],
  ])+'<p class="hint">本机 Token 按自然周（周一至周日）汇总。额度按所选模型组的在线周期计算。'+
    (view.historical ? ' 此账号显示上次同步的快照。' : '')+'</p>'+period+'</section>'
}
function historyPreview() {
  const points = lastDays(21)
  const max = Math.max(1,...points.map(p=>p.n))
  return '<section class="glass preview"><h2><button data-tab="history">消耗历史</button></h2><div class="preview-body">'+stats([
    ['今天',metric(view.today,view.identity)],['30 天',metric(view.last30,view.identity)],['累计',metric(view.total,view.identity)],
  ])+'<div class="bars" role="img" aria-label="最近 21 天用量">'+points.map(p=>'<i style="--size:'+Math.max(4,p.n/max*100)+'%" title="'+safe(activityLabel(p))+'"></i>').join('')+'</div></div></section>'
}
function accountLabel(account) {
  if (!account) return ''
  const label = account.alias || account.label || account.key
  return prefs.agent==='agy' && account.plan ? label+' · '+account.plan : label
}
function membershipCard() {
  const identity = view.identity
  const signedOutLabel = prefs.agent === 'claude' || (prefs.agent === 'codex' && view.state === 'signed-out')
  const account = accountLabel(identity) || (signedOutLabel ? '未登录' : '—')
  const plan = identity?.plan?.trim() || '—'
  const quota = identity ? preferredBucket() : null
  const weekly = quota?.weekly?.disabled ? null : quota?.weekly?.resetsAt
  const short = quota?.short?.disabled ? null : quota?.short?.resetsAt
  const reset = weekly || short
  const expiry = identity?.planExpiresOn
  const dateLabel = expiry ? '套餐到期' : weekly ? '周额度重置' : short ? '5 小时额度重置' : '到期 / 重置'
  const date = expiry || (reset ? new Date(reset * 1000).toISOString() : null)
  const dateValue = date ? '<time datetime="'+safe(date)+'">'+safe(expiry || time(reset))+'</time>' : '—'

  const resetLine = prefs.agent==='codex' && Number.isSafeInteger(identity?.resetCount)
    ? '<p class="reset-count">额度重置 '+full(identity.resetCount)+' 次</p>' : ''
  return '<section class="glass membership" aria-labelledby="membership-title">'+
    '<header class="membership-head"><h2 id="membership-title">会员卡片</h2>'+accountPicker()+'</header>'+
    '<dl><div class="member-account"><dt>账号</dt><dd title="'+safe(identity?.label || account)+'">'+safe(account)+'</dd></div>'+
    '<div class="member-plan"><dt>会员套餐</dt><dd title="'+safe(plan)+'">'+safe(plan)+'</dd></div>'+
    '<div class="member-date"><dt>'+dateLabel+'</dt><dd>'+dateValue+'</dd></div></dl>'+resetLine+
    (view.historical?'<p class="hint cached-quota">历史额度 · '+(view.quotaAt?'上次同步 '+safe(quotaSample()):'暂无同步记录')+'</p>':'')+
    (prefs.agent==='agy'?'<p class="hint">选择要查看的账号。要跟随新的登录，先在反重力 CLI 换号，再点「立即同步」。</p>':'')+'</section>'
}
function accountPicker() {
  if (prefs.agent==='claude') return ''
  const selected = view.historical ? view.identity?.key : ''
  const accounts = view.accounts??[]
  const current = accounts.find(account=>account.key===view.currentAccount)
  const history = accounts.filter(account=>account.key!==view.currentAccount)
  return '<label class="account-picker"><span>查看账号</span><select id="account-picker">'+
    '<option value=""'+(!selected?' selected':'')+'>'+safe(
      prefs.agent==='agy' && current ? '当前 · '+accountLabel(current) : view.currentAccount?'当前登录账号':'当前登录账号 · 待确认')+'</option>'+
    history.map(account=>'<option value="'+safe(account.key)+'"'+(account.key===selected?' selected':'')+'>'+
      safe(accountLabel(account))+'</option>').join('')+'</select></label>'
}
function overview() {
  if (prefs.agent === 'claude') return '<section class="glass empty"><h2>Claude Code</h2><p>预留接入位置</p></section>'
  const provider = agents.find(a=>a[0]===prefs.agent)
  const quota = preferredBucket()
  const id = view.identity
  const agy = prefs.agent === 'agy'
  const groups = view.buckets?.length>1
    ? '<label class="model-picker"><span>额度组</span><select id="group">'+view.buckets.map((g,i)=>'<option value="'+i+'" '+(i===prefs.group?'selected':'')+'>'+safe(g.name)+'</option>').join('')+'</select></label>' : ''
  return '<section class="glass account"><div class="account-head"><h2>'+badge(provider[0])+safe(provider[1])+'</h2>'+groups+
    '</div><div class="quota-grid">'+
    quotaRow('5 小时剩余',quota?.short)+quotaRow('周剩余',quota?.weekly)+'</div>'+stats([
      ['今天 Token',metric(view.today,id),full(view.today?.tokens)+' · 本机已归属记录'],
      ['30 天 Token',metric(view.last30,id),full(view.last30?.tokens)+' · 本机已归属记录'],
      ['累计 Token',metric(view.total,id),full(view.total?.tokens)+' · 本机已归属记录'],
      ['30 天成本估算',agy?agyCost(view.last30):cost(view.last30),'按有参考单价的本机记录计算'],
      ['今天成本估算',agy?agyCost(view.today):cost(view.today),'按有参考单价的本机记录计算'],
    ])+(agy?'<p class="hint">'+agyCostExplanation+'</p>':'')+
    recordedCoverage()+'</section>'+heatmap()+historyPreview()
}

function history() {
  const agy = prefs.agent === 'agy'
  const rows = view.history??[]
  const cutoff = historyRange === 'all' || historyRange === 'unassigned' ? 0 : Date.now()/1000 - Number(historyRange)*86400
  const selected = historyRange === 'unassigned' ? (view.unassignedHistory??[]) : rows.filter(r=>r[0]>=cutoff)
  const localRows = selected.map(([ts,model,source,n,usd,project])=>'<tr><td>'+time(ts)+'</td><td title="'+safe(project)+'">'+safe(model||'—')+
    '</td><td>'+safe(sourceNames[source]??source)+'</td><td class="num">'+full(n)+'</td><td class="num">'+(usd==null?'—':'US$'+money.format(usd)+(agy?' *':''))+'</td></tr>').join('')
  const other = view.official?.other
  const otherRow = historyRange === 'unassigned' || !(other>0) ? '' : '<tr class="other"><td>'+time(view.official.at)+
    '</td><td>—</td><td>其他设备（累计差额）</td><td class="num">'+full(other)+'</td><td class="num">—</td></tr>'
  return '<section class="glass list"><div class="section-title"><h2>消耗历史</h2><label><span class="sr-only">历史范围</span><select id="history-range">'+
    [['30','最近 30 天'],['7','最近 7 天'],['all','全部日期'],['unassigned','未归属记录']].map(([value,label])=>'<option value="'+value+'" '+
      (historyRange===value?'selected':'')+'>'+label+'</option>').join('')+'</select></label></div>'+
    (view.unassigned?.rows?' <p class="hint">未归属记录 '+full(view.unassigned.rows)+' 条 · '+full(view.unassigned.tokens)+' Token</p>':'')+
    (agy?recordedCoverage()+'<p class="hint">'+agyCostExplanation+'</p>':'')+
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
function sync() {
  const official=view.official
  const explanation=official?.other==null
    ? (official?.unscoped ? '有本机记录缺少账号标识，差额暂无数据。' : official && official.local>official.total ? '本机记录高于官方汇总，差额暂无数据。' : prefs.agent==='agy'?'AGY CLI 仅返回额度，暂无官方 Token 总数。':'等待可比较的官方汇总。')
    : '其他设备为官方累计 Token 减去同步时同账号的本机累计 Token。'
  const items=[
    ['本机记录',view.localAt ? time(view.localAt)+(view.localSourceErrors?' · '+view.localSourceErrors+' 个来源待重试':''):'等待扫描'],
    ['额度校准',quotaSample()],['最近尝试',time(view.attemptedAt)],
  ]
  return '<section class="glass sync"><div class="section-title"><h2>同步设置</h2><button data-action="sync" '+(flags.busy?'disabled':'')+
    '>'+(flags.busy?'同步中…':'立即同步')+'</button></div>'+
    '<div class="setup sync-schedule"><label for="sync-hours">同步间隔</label><select id="sync-hours">'+
    [[1,'1 小时'],[3,'3 小时'],[6,'6 小时'],[12,'12 小时'],[24,'每天一次']].map(([value,label])=>
      '<option value="'+value+'"'+(prefs.syncHours===value?' selected':'')+'>'+label+'</option>').join('')+
    '</select><label class="switch"><input type="checkbox" role="switch" id="sync-on-start" '+(prefs.syncOnStart?'checked':'')+
    '><span>启动时同步</span></label></div>'+
    '<label class="setup startup-setting" for="startup"><span>开机启动</span><input type="checkbox" role="switch" id="startup" '+
    (flags.autostart?'checked ':'')+(startupSaving?'disabled':'')+'></label>'+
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
function render() {
  const previous = document.querySelector('.body')
  const scroll = previous?.scrollTop??0
  const tableScroll = document.querySelector('.table-wrap')?.scrollTop??0
  const focused = document.activeElement
  const id = focused?.id
  const action = focused?.getAttribute('data-action')
  const selectedTab = focused?.getAttribute('data-tab')
  const isText = id === 'project-search' || id === 'folder-path'
  const textPosition = isText ? [focused.selectionStart,focused.selectionEnd] : null
  document.documentElement.dataset.theme=prefs.theme
  document.documentElement.dataset.window=panel?'panel':'ball'
  if (!panel) {
    const currentOrb = container.querySelector('.orb')
    if (currentOrb) {
      currentOrb.style.setProperty('--arc', ((remaining()??0)*3.6)+'deg')
      currentOrb.querySelector('strong').textContent=pct(remaining())
      const label=docked?'恢复悬浮球':remaining()==null?(states[view.state]??'等待同步'):'剩余 '+pct(remaining())
      currentOrb.title=label+(!docked&&view.quotaAt?' · '+time(view.quotaAt):'')
      currentOrb.setAttribute('aria-label',docked?label:label+'，展开或收起用量面板')
    } else {
      container.innerHTML=ball()
    }
    return
  }
  container.innerHTML='<main class="panel"><header class="titlebar"><h1><span class="title-ring" aria-hidden="true"></span>用量面板</h1>'+
    '<div class="controls">'+control('theme',prefs.theme==='dark'?'切换浅色主题':'切换深色主题','<span class="sun">☼</span><span class="moon">☾</span>')+
    '<button type="button" class="pill sync-control" data-action="sync" '+(flags.busy?'disabled':'')+'>'+
      (flags.busy?'同步中…':'立即同步')+'</button>'+
    control('pin',prefs.pinned?'已置顶，点击取消':'未置顶，点击置顶',
      '<span class="pin" aria-hidden="true"></span><span class="pin-slash" aria-hidden="true"></span>',prefs.pinned)+
    control('toggle','收起面板','<span class="close-icon" aria-hidden="true">×</span>')+
    '</div></header><div class="agents" role="group" aria-label="选择 Agent">'+agents.map(([key,label])=>
      '<button data-agent="'+key+'" aria-pressed="'+(prefs.agent===key)+'">'+badge(key)+'<span>'+label+'</span></button>').join('')+
    '</div><nav aria-label="面板导航">'+tabs.map(([key,label])=>'<button data-tab="'+key+'" '+(key===tab?'aria-current="page"':'')+'>'+label+'</button>').join('')+
    '</nav><div class="body">'+membershipCard()+weeklySummary()+body()+'</div><footer><span>额度更新于 '+safe(quotaSample())+
    '</span><span role="status">'+safe(error||(flags.busy?'同步中…':states[view.state]??'等待同步'))+'</span></footer></main>'
  document.querySelector('.body').scrollTop=scroll
  const wrap=document.querySelector('.table-wrap')
  if(wrap) wrap.scrollTop=tableScroll
  const target = id ? document.getElementById(id) : action ? container.querySelector('[data-action="'+action+'"]') :
    selectedTab ? container.querySelector('nav [data-tab="'+selectedTab+'"]') : null
  target?.focus({preventScroll:true})
  if (isText&&textPosition?.[0]!=null) target?.setSelectionRange?.(...textPosition)
}
async function load() {
  if (!native || changing) return
  const current=++serial
  try {
    let result=await invoke('dashboard', panel ? {account:selectedAccounts.get(prefs.agent)??null} : {})
    if (current!==serial || changing) return
    if (panel && result.settings.agent==='agy' && result.view.currentAccount) {
      const next = result.view.currentAccount
      const switched = lastAgyLogin && lastAgyLogin !== next
      lastAgyLogin = next
      if (switched && selectedAccounts.get('agy')) {
        selectedAccounts.delete('agy')
        result=await invoke('dashboard', {account:null})
        if (current!==serial || changing) return
      }
    }
    prefs=result.settings
    view=result.view
    if(startupSaving) result.autostart=flags.autostart
    flags=result
    error=''
    render()
  } catch (e) {
    error='读取用量记录失败'
    if (panel) render()
  }
}
async function update(updatePrefs) {
  changing=true
  serial+=1
  const agentChanged = updatePrefs.agent && updatePrefs.agent !== prefs.agent
  if (agentChanged) view = {}
  prefs={...prefs,...updatePrefs}
  render()
  if (agentChanged && panel) document.querySelector('.body').scrollTop=0
  try { if(native) await invoke('preferences',{theme:prefs.theme, agent:prefs.agent, group:prefs.group, pinned:prefs.pinned}) }
  catch { error='保存设置失败' }
  finally { changing=false }
  await load()
}
let panelAnimation
let panelSequence=0
async function animatePanel({ sequence, open, origin }) {
  if (sequence <= panelSequence) return
  panelSequence=sequence

  const style=getComputedStyle(container)
  const opacity=Number(style.opacity)
  const transform=style.transform
  panelAnimation?.cancel()
  container.style.transformOrigin=origin.map((value) => `${value*100}%`).join(' ')
  const rest={opacity:1, transform:'none'}
  const tucked={opacity:0, transform:'scale(.94)'}
  const reducedMotion=matchMedia('(prefers-reduced-motion: reduce)').matches
  const destination=open ? rest : tucked
  const duration=reducedMotion ? 0 : Math.round((open ? 190 : 150)*Math.abs(destination.opacity-opacity))
  const animation=container.animate([
    opacity===0 ? tucked : {opacity, transform},
    destination,
  ], {duration, easing:open?'cubic-bezier(.18,.76,.25,1)':'cubic-bezier(.4,0,.85,.55)', fill:'both'})
  panelAnimation=animation

  const measurement=window.usageBallVerifyMotion ? {durationMs:duration, elapsedMs:0, frames:[]} : null
  const started=performance.now()
  let frameRequest
  const sample=()=>{
    const current=getComputedStyle(container)
    const scale=current.transform==='none' ? 1 : new DOMMatrixReadOnly(current.transform).a
    measurement.frames.push([Number(current.opacity), scale])
  }
  const sampleFrame=()=>{
    sample()
    frameRequest=requestAnimationFrame(sampleFrame)
  }
  if (measurement) sampleFrame()
  try { await animation.finished }
  catch { return }
  finally { if (measurement) cancelAnimationFrame(frameRequest) }
  if (sequence!==panelSequence) return
  if (measurement) {
    sample()
    measurement.elapsedMs=performance.now()-started
  }
  await invoke('panel_motion_finished', {sequence, measurement})
}

async function toggle() { if(native) await invoke('toggle_panel') }
container.addEventListener('click', async (ev)=>{
  const button=ev.target.closest('button')
  if (!button) return
  if (button.dataset.agent) {
    projectFilter=''
    folderInput=''
    folderStatus=''
    historyRange='30'
    await update({agent:button.dataset.agent,group:0})
  }
  if(button.dataset.tab) {
    tab=button.dataset.tab
    render()
    document.querySelector('.body').scrollTop=0
  }
  if (button.dataset.activity) {
    activityRange=button.dataset.activity
    render()
  }
  switch(button.dataset.action) {
    case 'toggle':
      if (panel || !dragged || ev.detail===0) await toggle()
      break
    case 'theme':
      await update({theme:prefs.theme==='dark'?'light':'dark'})
      break
    case 'pin':
      await update({pinned:!prefs.pinned})
      break
    case 'sync':
      if(native) {
        try {
          if (prefs.agent==='agy') selectedAccounts.delete('agy')
          await invoke('refresh_quota')
          await load()
        }
        catch { error='发起同步失败'; render() }
      }
      break
  }
})
container.addEventListener('change', async (ev)=>{
  const el=ev.target
  if(el.id==='group') await update({group:Number(el.value)})
  if(el.id==='account-picker') {
    selectedAccounts.set(prefs.agent,el.value)
    historyRange='30'
    await load()
    document.querySelector('.body').scrollTop=0
  }
  if(el.id==='history-range') {historyRange=el.value;render()}
  if((el.id==='sync-hours'||el.id==='sync-on-start')&&native) {
    const hours=Number(document.querySelector('#sync-hours').value)
    const onStart=document.querySelector('#sync-on-start').checked
    try {
      await invoke('sync_settings',{hours,onStart})
      await load()
    } catch { error='保存同步设置失败'; render() }
  }
  if(el.id==='startup'&&native) {
    startupSaving=true
    el.disabled=true
    try {
      flags.autostart=await invoke('startup',{enabled:el.checked})
      error=''
    } catch { error='无法更改开机启动设置' }
    finally {
      startupSaving=false
      serial+=1
      render()
    }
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
  if (ev.target.id==='project-search') {
    projectFilter=ev.target.value
    document.querySelector('#project-rows').innerHTML=projectRows()
  }
  if (ev.target.id==='folder-path') folderInput=ev.target.value
})
window.addEventListener('keydown',(ev)=>{
  if(panel&&ev.key==='Escape') {ev.preventDefault();void toggle()}
})

let pointer
let dragged=false
let dragRequest=Promise.resolve()
function queueDrag(phase, grab) {
  dragRequest=dragRequest.then(()=>invoke('drag_windows',{phase, grab}))
    .catch(error=>console.error('Window drag failed', error))
  return dragRequest
}
function moveDrag(gesture) {
  if (gesture.moving) {
    gesture.pending=true
    return
  }
  gesture.moving=true
  gesture.pending=false
  void queueDrag('move').then(()=>{
    gesture.moving=false
    if (pointer===gesture && gesture.pending) moveDrag(gesture)
  })
}
container.addEventListener('pointerdown',(ev)=>{
  if (ev.button!==0 || !ev.isPrimary) return
  dragged=false
  const handle=ev.target.closest(panel?'.titlebar h1':'.orb')
  if (!native || docked || !handle || ev.pointerType!=='mouse') return
  pointer={id:ev.pointerId,x:ev.clientX,y:ev.clientY,scale:window.devicePixelRatio}
  // The panel can re-render during a gesture. The container survives those updates.
  const capture=panel ? container : handle
  capture.setPointerCapture(ev.pointerId)
})
window.addEventListener('pointermove',(ev)=>{
  if (pointer?.id!==ev.pointerId || !(ev.buttons&1)) return
  if (!dragged) {
    if (Math.hypot(ev.clientX-pointer.x,ev.clientY-pointer.y)*pointer.scale<5) return
    dragged=true
    void queueDrag('start',[pointer.x,pointer.y].map(value=>Math.round(value*pointer.scale)))
    return
  }
  moveDrag(pointer)
})
function finishDrag(ev) {
  if (pointer?.id!==ev.pointerId) return
  pointer=null
  if (dragged) void queueDrag(ev.type==='pointerup'?'finish':'cancel')
}
window.addEventListener('pointerup',finishDrag)
window.addEventListener('pointercancel',finishDrag)
window.addEventListener('lostpointercapture',finishDrag)
if(native&&!panel) {
  window.addEventListener('contextmenu',(ev)=>{
    ev.preventDefault()
    void invoke('ball_menu')
  })
}
render()
if(native) {
  await listen('usage-changed',load)
  if(panel) {
    await listen('panel-motion',({payload})=>{ void animatePanel(payload) }, {
      target:{kind:'WebviewWindow',label:'panel'},
    })
    await listen('open-sync-settings',()=>{
      tab='sync'
      render()
      document.querySelector('.body').scrollTop=0
    }, {target:{kind:'WebviewWindow',label:'panel'}})
    void animatePanel(await invoke('panel_motion_state'))
  } else {
    await listen('ball-dock',async({payload:{side,hidden,generation}})=>{
      docked=hidden
      render()
      try {
        await moveOrb(container.querySelector('.orb'),side,hidden)
        await invoke('ball_dock_finished',{generation})
      } catch { /* A new motion cancels the previous one. */ }
    }, {target:{kind:'WebviewWindow',label:'ball'}})
  }
  await load()
  await invoke('web_ready', {domReady: Boolean(document.querySelector(panel ? 'main.panel nav' : 'button.orb'))})
}
