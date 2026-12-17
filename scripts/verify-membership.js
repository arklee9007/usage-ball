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
        const {identity, state} = snapshot.view;
        const dateLabel = '套餐到期';
        const expiry = identity?.planExpiresOn;
        const date = expiry ?? null;
        const signedOutLabel = agent === 'claude' || (agent === 'codex' && state === 'signed-out');
        const rawLabel = identity?.label?.trim() || identity?.key?.trim() || '';
        const hideEmail = localStorage.getItem('usage-ball.hide-email') !== 'false';
        const mask = (s) => {
          const at = s.indexOf('@');
          if (at <= 0) return s;
          const local = s.slice(0, at), domain = s.slice(at + 1);
          if (local.length > 5) return local.slice(0, 3) + '•••' + local.slice(-2) + '@' + domain;
          if (local.length > 2) return local[0] + '•••' + local.slice(-1) + '@' + domain;
          return '•••@' + domain;
        };
        const label = hideEmail && rawLabel.includes('@') ? mask(rawLabel) : rawLabel;
        const account = label || (signedOutLabel ? '未登录' : '—');
        const rawPlan = identity?.plan?.trim();
        const plan = !rawPlan ? '—' : (/^[a-z][a-z0-9 _-]*$/.test(rawPlan) ? rawPlan[0].toUpperCase() + rawPlan.slice(1) : rawPlan);
        const cardRect = card?.getBoundingClientRect();
        const bodyRect = document.querySelector('.body').getBoundingClientRect();
        return card === document.querySelector('.body').firstElementChild &&
          cardRect.height > 0 && cardRect.top >= bodyRect.top - 1 && cardRect.bottom <= bodyRect.bottom + 1 &&
          cardRect.left >= bodyRect.left && cardRect.right <= bodyRect.right &&
          text(card, 'h2') === '会员卡片' && text(card, '.member-account dd > span:first-child') === account &&
          text(card, '.member-plan dd') === plan && text(card, '.member-date dt') === dateLabel &&
          card.classList.contains('glass') && !card.querySelector('.reset-count') &&
          Boolean(card.querySelector('#account-picker')) === (agent !== 'claude') &&
          text(card, '.member-date dd') === (expiry ?? '—') &&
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
