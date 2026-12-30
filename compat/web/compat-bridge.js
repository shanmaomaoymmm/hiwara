/*
 * Hiwara 兼容桥：让同一份桌面 Vue dist 在老版 Windows + Supermium 下以为自己运行在 Tauri 中。
 * - invoke 走本机回环 /api/compat/invoke，由 hiwara-compat 调用 hiwara-core
 * - 事件走 /api/events (SSE)，由 Rust events::emit 推送
 * - 事件监听表在本地维护，不改协议
 */
(function () {
  'use strict';

  var callbacks = {};
  var events = {};
  var seq = 1;
  window.__HIWARA_COMPAT__ = true;
  // @tauri-apps/api/core 2.x 的 isTauri() 检查 window.isTauri，
  // 缺失会让 database.ts 等初始化走到浏览器分支。
  window.isTauri = true;

  function toError(value) {
    if (value instanceof Error) return value.message;
    if (typeof value === 'string') return value;
    try { return JSON.stringify(value); } catch (e) { return String(value); }
  }

  function finish(text, resolve, reject) {
    var result;
    try { result = typeof text === 'string' ? JSON.parse(text) : text; }
    catch (e) { reject(new Error('桥接返回不是合法 JSON：' + toError(text))); return; }
    if (!result || result.ok !== true) {
      reject(new Error(result && result.error ? result.error : '调用失败'));
      return;
    }
    resolve(result.data);
  }

  function nativeInvoke(payload) {
    return fetch('/api/compat/invoke', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: payload,
    }).then(function (res) { return res.text(); }).then(function (text) {
      return new Promise(function (resolve, reject) { finish(text, resolve, reject); });
    });
  }

  var internals = {
    metadata: {
      currentWindow: { label: 'main' },
      windows: { main: { label: 'main' } },
    },
    transformCallback: function (callback, once) {
      var id = 'cb' + (seq++);
      callbacks[id] = { fn: callback, once: !!once };
      return id;
    },
    unregisterCallback: function (id) { delete callbacks[id]; },
    convertFileSrc: function (filePath) { return filePath; },

    invoke: function (cmd, args, options) {
      args = args || {};
      if (cmd === 'plugin:event|listen') {
        var event = args.event;
        var handlerId = String(args.handler);
        var eventId = 'evt' + (seq++);
        if (!events[event]) events[event] = {};
        events[event][eventId] = handlerId;
        return Promise.resolve(eventId);
      }
      if (cmd === 'plugin:event|unlisten') {
        var ev = args.event;
        if (events[ev] && args.eventId) delete events[ev][String(args.eventId)];
        return Promise.resolve();
      }

      // 原生装饰下这些窗口命令不会被调用；保留空实现，避免误触发时抛错。
      if (cmd === 'window_start_move') return Promise.resolve();
      if (cmd === 'plugin:window|isMaximized') return Promise.resolve(false);
      if (cmd === 'plugin:window|minimize') return Promise.resolve();
      if (cmd === 'plugin:window|toggleMaximize') return Promise.resolve();
      if (cmd === 'plugin:window|setTheme') return Promise.resolve();
      if (cmd === 'plugin:window|close') return Promise.resolve();

      return nativeInvoke(JSON.stringify({ cmd: cmd, args: args }));
    },
  };

  function dispatchEvent(event, payload) {
    var bucket = events[event];
    if (!bucket) return;
    Object.keys(bucket).forEach(function (eventId) {
      var cb = callbacks[bucket[eventId]];
      if (!cb) return;
      try { cb.fn({ event: event, payload: payload, id: bucket[eventId] }); }
      catch (e) { /* 单个监听器异常不影响其他监听器 */ }
      if (cb.once) delete callbacks[bucket[eventId]];
    });
  }

  function connectEvents() {
    try {
      var es = new EventSource('/api/events');
      es.onmessage = function (msg) {
        try {
          var frame = JSON.parse(msg.data);
          dispatchEvent(frame.event, frame.payload);
        } catch (e) { /* 忽略无效帧 */ }
      };
      es.onerror = function () { /* EventSource 自动重连 */ };
    } catch (e) { /* 某些内核不支持 EventSource 时降级无事件 */ }
  }
  connectEvents();

  window.__TAURI_INTERNALS__ = internals;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: function () {} };
  window.__TAURI__ = {
    core: { invoke: internals.invoke, transformCallback: internals.transformCallback },
  };
})();
