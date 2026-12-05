/** 12306 本机只读账号：扫码登录、手动检查本人行程；不碰购票和写操作。 */
import { api } from '../api/client';
import {
  ACCOUNT_TRIP_DISCLAIMER,
  type AccountStatusPayload,
  type AccountTripReminder,
  type AccountTripsPayload,
  type AccountTripSegment,
} from '../api/types';
import { button, el } from '../dom';

export interface AccountDialogHandle {
  open(): void;
}

function expiryText(status: AccountStatusPayload): string {
  if (!status.expiresAt) return '';
  const date = new Date(status.expiresAt);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleString('zh-CN', { hour12: false });
}

function checkedText(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleString('zh-CN', { hour12: false });
}

export function createAccountDialog(): AccountDialogHandle {
  const dialog = el('dialog', 'dialog account-dialog');
  dialog.setAttribute('aria-label', '12306 只读账号');
  const body = el('div', 'dialog-body');
  const title = el('h3', 'dialog-title', '12306 只读账号');
  const notice = el(
    'div',
    'notice-bar',
    '仅限本机使用。扫码登录后会话写入本机私有文件（0600），服务重启可恢复；登录只用于本人订单，不会提高公共时刻表 / 余票查询额度。不接收密码。',
  );
  const disclaimer = el('div', 'notice-bar account-disclaimer', ACCOUNT_TRIP_DISCLAIMER);
  const statusLine = el('div', 'account-status', '正在读取账号状态…');
  const message = el('div', 'notice-bar account-message');
  message.hidden = true;
  const qrBox = el('div', 'account-qr-box');
  const qrImage = el('img', 'account-qr');
  qrImage.alt = '12306 登录二维码';
  const qrHint = el('div', 'account-qr-hint', '二维码约 20 秒有效，失效后会自动刷新；请扫当前画面');
  qrBox.append(qrImage, qrHint);
  qrBox.hidden = true;

  const tripsPanel = el('section', 'account-trips');
  tripsPanel.setAttribute('aria-label', '本人行程提醒');
  const tripsTitle = el('h4', 'dialog-subtitle', '本人未出行行程');
  const tripsSummary = el('div', 'account-trip-summary', '登录后可手动检查。');
  const reminderList = el('div', 'account-reminders');
  reminderList.setAttribute('aria-live', 'polite');
  const tripList = el('div', 'account-trip-list');
  const tripWarnings = el('div', 'account-trip-warnings');
  tripsPanel.append(tripsTitle, tripsSummary, reminderList, tripList, tripWarnings);
  tripsPanel.hidden = true;

  const actions = el('div', 'dialog-actions');
  const loginBtn = button('生成登录二维码', 'btn btn-primary');
  const checkBtn = button('检查本人行程', 'btn btn-primary');
  checkBtn.hidden = true;
  const logoutBtn = button('退出账号', 'btn');
  const closeBtn = button('关闭', 'btn');
  actions.append(loginBtn, checkBtn, logoutBtn, closeBtn);
  body.append(title, notice, disclaimer, statusLine, qrBox, tripsPanel, message, actions);
  dialog.append(body);
  document.body.append(dialog);

  let pollTimer: number | undefined;
  let refreshTimer: number | undefined;
  let pollId = '';
  let generation = 0;
  let active = false;
  let pollFailures = 0;
  let refreshFailures = 0;
  let checking = false;

  function setMessage(text: string): void {
    message.textContent = text;
    message.hidden = !text;
  }

  function stopPoll(): void {
    if (pollTimer !== undefined) window.clearTimeout(pollTimer);
    if (refreshTimer !== undefined) window.clearTimeout(refreshTimer);
    pollTimer = undefined;
    refreshTimer = undefined;
    pollId = '';
  }

  function render(status: AccountStatusPayload): void {
    loginBtn.hidden = status.loggedIn;
    checkBtn.hidden = !status.loggedIn;
    logoutBtn.hidden = !status.loggedIn;
    if (status.loggedIn) {
      statusLine.textContent = '已登录：' + (status.username || '12306 用户') +
        (status.expiresAt ? '；本机会话至 ' + expiryText(status) : '');
      qrBox.hidden = true;
      tripsSummary.textContent = '点击“检查本人行程”读取 12306 未出行订单。';
    } else {
      statusLine.textContent = '未登录。登录后可手动检查本人未出行行程。';
      tripsPanel.hidden = true;
    }
  }

  function tripLine(trip: AccountTripSegment): HTMLElement {
    const row = el('article', 'account-trip');
    const head = el('div', 'account-trip-head');
    head.append(
      el('strong', 'account-trip-train', trip.train),
      el('span', 'account-trip-date', trip.travelDate),
      el('span', 'account-trip-status', trip.status || '状态未知'),
    );
    const route = el('div', 'account-trip-route');
    route.textContent = trip.from + ' ' + trip.departTime + ' → ' + trip.to + ' ' +
      trip.arriveTime + (trip.arriveDate !== trip.travelDate
        ? '（' + trip.arriveDate.slice(5) + '）'
        : '');
    const extra = el('div', 'account-trip-extra');
    extra.textContent = [
      '订单 ' + trip.orderIndex,
      trip.seatType,
    ].filter(Boolean).join(' · ');
    row.append(head, route, extra);
    return row;
  }

  function reminderLine(item: AccountTripReminder): HTMLElement {
    const row = el(
      'div',
      'account-reminder account-reminder-' + item.level,
      item.message,
    );
    return row;
  }

  function renderTrips(payload: AccountTripsPayload): void {
    disclaimer.textContent = payload.disclaimer || ACCOUNT_TRIP_DISCLAIMER;
    tripsPanel.hidden = false;
    if (payload.state === 'logged-out') {
      tripsSummary.textContent = payload.message || '尚未登录 12306。';
      reminderList.replaceChildren();
      tripList.replaceChildren();
      tripWarnings.replaceChildren();
      return;
    }
    if (payload.state === 'error') {
      tripsSummary.textContent = payload.message || '读取本人行程失败。';
      reminderList.replaceChildren();
      tripList.replaceChildren();
      tripWarnings.replaceChildren();
      return;
    }
    const checked = checkedText(payload.checkedAt);
    tripsSummary.textContent = payload.trips.length === 0
      ? (payload.message || '没有查到未出行行程。')
      : '共 ' + payload.trips.length + ' 段车票；按 ' + payload.minTransferMinutes +
        ' 分钟最小换乘时间检查。' + (checked ? '检查时间 ' + checked + '。' : '');
    reminderList.replaceChildren(...(
      payload.reminders.length > 0
        ? payload.reminders.map(reminderLine)
        : [el('div', 'account-reminder account-reminder-info', '本次检查未发现停运、晚点或换乘余量不足。')]
    ));
    tripList.replaceChildren(...payload.trips.map(tripLine));
    tripWarnings.replaceChildren(...payload.warnings.map((text) => {
      const row = el('div', 'account-trip-warning', text);
      return row;
    }));
  }

  async function refresh(): Promise<void> {
    try {
      render(await api.accountStatus());
    } catch (error) {
      statusLine.textContent = '账号状态读取失败';
      setMessage(error instanceof Error ? error.message : String(error));
    }
  }

  function schedulePoll(current: number): void {
    pollTimer = window.setTimeout(() => void poll(current), 1000);
  }

  function scheduleRefresh(current: number, text: string): void {
    if (!active || current !== generation) return;
    setMessage(text);
    refreshTimer = window.setTimeout(() => {
      if (active && current === generation) void startLogin(true);
    }, 500);
  }

  async function poll(current: number): Promise<void> {
    if (!pollId || !active || current !== generation) return;
    try {
      const result = await api.pollAccountQr(pollId);
      if (!active || current !== generation) return;
      pollFailures = 0;
      setMessage(result.message);
      if (result.status === 'confirmed') {
        stopPoll();
        if (result.account) render(result.account);
        else await refresh();
        return;
      }
      if (result.status === 'expired') {
        scheduleRefresh(current, '二维码已失效，正在自动刷新…');
        return;
      }
      if (result.status === 'error') {
        scheduleRefresh(current, result.message + '，正在换一张新码…');
        return;
      }
      schedulePoll(current);
    } catch (error) {
      if (!active || current !== generation) return;
      pollFailures++;
      if (pollFailures <= 1) {
        setMessage('扫码状态读取失败，正在重试…');
        schedulePoll(current);
        return;
      }
      scheduleRefresh(current, '扫码状态读取失败，正在换一张新码…');
    }
  }

  async function startLogin(auto = false): Promise<void> {
    if (!active) return;
    const current = ++generation;
    stopPoll();
    setMessage('');
    loginBtn.disabled = true;
    try {
      const qr = await api.startAccountQr();
      if (!active || current !== generation) return;
      pollId = qr.id;
      qrImage.src = qr.image;
      qrBox.hidden = false;
      pollFailures = 0;
      refreshFailures = 0;
      setMessage(auto ? '二维码已自动刷新，请扫新码。' : '二维码已生成，请用 12306 App 扫码。');
      schedulePoll(current);
    } catch (error) {
      if (!active || current !== generation) return;
      refreshFailures++;
      const detail = error instanceof Error ? error.message : String(error);
      if (auto && refreshFailures <= 3) {
        setMessage('自动刷新失败，正在重试…');
        refreshTimer = window.setTimeout(() => {
          if (active && current === generation) void startLogin(true);
        }, 1500);
      } else {
        setMessage('生成二维码失败：' + detail);
      }
    } finally {
      if (active && current === generation) loginBtn.disabled = false;
    }
  }

  async function logout(): Promise<void> {
    active = false;
    generation++;
    stopPoll();
    qrBox.hidden = true;
    tripsPanel.hidden = true;
    reminderList.replaceChildren();
    tripList.replaceChildren();
    tripWarnings.replaceChildren();
    try {
      render(await api.logoutAccount());
      setMessage('已退出本机账号会话。');
    } catch (error) {
      setMessage('退出失败：' + (error instanceof Error ? error.message : String(error)));
    }
  }

  function clearTrips(): void {
    tripsPanel.hidden = true;
    reminderList.replaceChildren();
    tripList.replaceChildren();
    tripWarnings.replaceChildren();
  }

  async function checkTrips(): Promise<void> {
    if (checking || !active) return;
    checking = true;
    checkBtn.disabled = true;
    checkBtn.textContent = '正在检查…';
    setMessage('正在读取 12306 未出行订单并核验停运、晚点与换乘余量…');
    tripsPanel.hidden = false;
    tripsSummary.textContent = '正在检查…';
    try {
      const payload = await api.accountTrips();
      if (!active) return;
      renderTrips(payload);
      setMessage(payload.state === 'ok' ? '检查完成。提醒仅供参考。' : (payload.message || ''));
    } catch (error) {
      if (!active) return;
      disclaimer.textContent = ACCOUNT_TRIP_DISCLAIMER;
      tripsPanel.hidden = false;
      tripsSummary.textContent = '检查失败';
      reminderList.replaceChildren();
      tripList.replaceChildren();
      tripWarnings.replaceChildren();
      setMessage('检查失败：' + (error instanceof Error ? error.message : String(error)));
    } finally {
      checking = false;
      checkBtn.disabled = false;
      checkBtn.textContent = '检查本人行程';
    }
  }

  loginBtn.addEventListener('click', () => void startLogin());
  checkBtn.addEventListener('click', () => void checkTrips());
  logoutBtn.addEventListener('click', () => void logout());
  closeBtn.addEventListener('click', () => dialog.close());
  dialog.addEventListener('close', () => {
    active = false;
    generation++;
    stopPoll();
    qrBox.hidden = true;
    clearTrips();
  });

  return {
    open(): void {
      if (!dialog.open) dialog.showModal();
      active = true;
      loginBtn.disabled = false;
      clearTrips();
      void refresh();
    },
  };
}
