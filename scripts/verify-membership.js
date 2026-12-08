// Run inside the installed panel when launched with --verify-webview.
window.usageBallMembershipCheck = null;
void (async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const button = (name, value) => document.querySelector(`button[data-${name}="${value}"]`);
  const text = (card, selector) => card?.querySelector(selector)?.textContent;
  const original = (await invoke('dashboard')).settings;
  const results = [];

  try {
    for (const agent of ['codex', 'agy', 'claude']) {
      button('tab', 'quota').click();
      const selector = button('agent', agent);
      if (selector.getAttribute('aria-pressed') === 'false') {
        selector.click();
        const expectedPending = agent === 'claude' ? '未登录' : '—';
        if (text(document.querySelector('.membership'), '.member-account dd') !== expectedPending) {
          return {error: `${agent}: previous account was not cleared on switch`};
        }
      }

      const matches = (card, snapshot) => {
        const {identity, state, buckets} = snapshot.view;
        const group = buckets[snapshot.settings.group] ?? buckets[0];
        const weekly = group?.weekly.disabled ? null : group?.weekly.resetsAt;
        const short = group?.short.disabled ? null : group?.short.resetsAt;
        const dateLabel = identity?.planExpiresOn ? '套餐到期' : identity && weekly ? '周额度重置' :
          identity && short ? '5 小时额度重置' : '到期 / 重置';
        const instant = identity && (weekly || short) ? new Date((weekly || short) * 1000) : null;
        const date = identity?.planExpiresOn ?? instant?.toISOString() ?? null;
        const time = instant?.toLocaleString('zh-CN', {
          month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false,
        }).replaceAll('/', '-');
        const signedOutLabel = agent === 'claude' || (agent === 'codex' && state === 'signed-out');
        const label = identity?.alias || identity?.label?.trim();
        const account = agent === 'agy' && label && identity?.plan ? label + ' · ' + identity.plan :
          label || (signedOutLabel ? '未登录' : '—');
        const plan = identity?.plan?.trim() || '—';
        const resetCount = identity?.resetCount;
        const resetLine = agent === 'codex' && Number.isSafeInteger(resetCount)
          ? '额度重置 ' + new Intl.NumberFormat('zh-CN').format(resetCount) + ' 次' : undefined;
        const cardRect = card?.getBoundingClientRect();
        const bodyRect = document.querySelector('.body').getBoundingClientRect();
        return card === document.querySelector('.body').firstElementChild &&
          cardRect.height > 0 && cardRect.top >= bodyRect.top - 1 && cardRect.bottom <= bodyRect.bottom + 1 &&
          cardRect.left >= bodyRect.left && cardRect.right <= bodyRect.right &&
          text(card, 'h2') === '会员卡片' && text(card, '.member-account dd') === account &&
          text(card, '.member-plan dd') === plan && text(card, '.member-date dt') === dateLabel &&
          card.classList.contains('glass') && text(card, '.reset-count') === resetLine &&
          Boolean(card.querySelector('#account-picker')) === (agent !== 'claude') &&
          text(card, '.member-date dd') === (identity?.planExpiresOn ?? time ?? '—') &&
          (card.querySelector('time')?.getAttribute('datetime') ?? null) === date;
      };

      let snapshot;
      const deadline = performance.now() + 7000;
      do {
        const current = await invoke('dashboard', {agent});
        if (current.settings.agent === agent && matches(document.querySelector('.membership'), current)) {
          snapshot = current;
          break;
        }
        await new Promise(resolve => setTimeout(resolve, 100));
      } while (performance.now() < deadline);
      if (!snapshot) return {error: `${agent}: membership card did not match its dashboard data`};

      const tabs = ['quota', 'history', 'projects', 'sync'];
      for (const tab of tabs) {
        button('tab', tab).click();
        if (!matches(document.querySelector('.membership'), snapshot)) {
          return {error: `${agent}/${tab}: membership card is missing, clipped or has incorrect values`};
        }
      }
      const card = document.querySelector('.membership');
      results.push({agent, tabs, hasAccount: !!snapshot.view.identity?.label?.trim(),
        hasPlan: !!snapshot.view.identity?.plan?.trim(), dateLabel: text(card, '.member-date dt'),
        signedOut: text(card, '.member-account dd') === '未登录', resetCount: snapshot.view.identity?.resetCount ?? null});
    }
    return {cards: results};
  } finally {
    const {theme, agent, group, pinned} = original;
    await invoke('preferences', {theme, agent, group, pinned});
    button('tab', 'quota').click();
  }
})().then(result => { window.usageBallMembershipCheck = result; }, () => {
  window.usageBallMembershipCheck = {error: 'Membership check could not read or restore the installed app'};
});
