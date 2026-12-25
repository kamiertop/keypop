// SPDX-License-Identifier: MIT
/**
 * Keypop OSD 扩展（GNOME 45+，ESM）。
 *
 * 提供按键显示与拖动定位：
 * - 监听 Keypop 的 Unix Socket（JSON Lines）
 * - 在 Shell Chrome 图层按记忆坐标弹出按键，不抢焦点、不弹系统通知
 * - 默认隐藏且点击穿透；进入“拖动定位”模式后可拖动，松手把坐标发回 主程序 持久化
 *
 * 协议见 src/proto.rs。
 */

import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import St from 'gi://St';
import Clutter from 'gi://Clutter';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension, gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';

const SOCKET_NAME = 'keypop-gui.sock';
const RETRY_MIN_MS = 500;

// 主程序 不可用时的兜底外观
const DEFAULT_APPEARANCE = Object.freeze({
    font_size: 28,
    border_radius: 16,
    opacity: 0.92,
    hide_delay_ms: 1200,
    fade_duration_ms: 400,
    bg_color: '#14141a',
    text_color: '#ffffff',
});

/** `#rrggbb` → `rgba(r, g, b, a)`；非法输入退回 `fallback`。 */
function cssColor(hex, alpha, fallback) {
    const m = /^#?([0-9a-f]{6})$/i.exec(String(hex ?? '').trim());
    const v = m ? parseInt(m[1], 16) : parseInt(fallback, 16);
    const r = (v >> 16) & 0xff;
    const g = (v >> 8) & 0xff;
    const b = v & 0xff;
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

export default class KeypopExtension extends Extension {
    enable() {
        this._cancellable = new Gio.Cancellable();
        this._connection = null;
        this._input = null;
        this._output = null;
        this._reconnectSource = 0;
        this._config = null;
        this._paused = false;
        this._dragging = false;
        this._dragOffset = null;

        this._delay = RETRY_MIN_MS;
        this._buildOsd();
        this._monitorsChanged = Main.layoutManager.connect('monitors-changed', () => {
            this._reportMonitors();
            if (this._osd.visible)
                this._applyPosition();
        });
        // 启动应用时立即连接，服务不在时逐步减少重试次数。
        try {
            this._socketMonitor = Gio.File.new_for_path(this._socketPath())
                .monitor_file(Gio.FileMonitorFlags.NONE, this._cancellable);
            this._socketMonitor.connect('changed', (_source, _f, _other, event) => {
                if (event === Gio.FileMonitorEvent.CREATED && !this._connection && this._cancellable) {
                    this._delay = RETRY_MIN_MS;
                    this._connect();
                }
            });
        } catch {
            this._socketMonitor = null;
        }
        this._connect();
    }

    disable() {
        Main.layoutManager.disconnect(this._monitorsChanged);
        this._socketMonitor?.cancel();
        this._socketMonitor = null;
        if (this._reconnectSource) {
            GLib.Source.remove(this._reconnectSource);
            this._reconnectSource = 0;
        }
        this._cancellable.cancel();
        this._disconnect();
        this._cancellable = null;

        this._overlay.destroy();
        this._overlay = null;
        if (this._osd) {
            this._osd.remove_all_transitions();
            this._osd.destroy();
            this._osd = null;
            this._parts = [];
        }
        this._config = null;
        this._dragging = false;
    }

    // ------------------------------------------------------------------
    // OSD 悬浮框
    // ------------------------------------------------------------------

    _buildOsd() {
        // 拖动定位用的全屏遮罩：平时不可见；可见时拦截整个屏幕的指针事件，
        // 这样指针移出悬浮框也不会丢事件（GNOME 51 的输入区域由 reactive actor 决定）
        this._overlay = new St.Widget({
            style_class: 'keypop-drag-overlay',
            reactive: true,
            track_hover: false,
            visible: false,
        });
        this._overlay.set_style('background-color: rgba(0, 0, 0, 0.18);');
        this._overlay.connect('button-press-event', (_a, event) => this._onDragPressed(event));
        this._overlay.connect('motion-event', (_a, event) => this._onDragMotion(event));
        this._overlay.connect('button-release-event', (_a, event) => this._onDragReleased(event));
        Main.layoutManager.addTopChrome(this._overlay);

        this._parts = [];
        // 默认隐藏、不可交互（点击穿透），按键时才 show()；后加入的 chrome 在上层，所以它在遮罩之上
        const box = new St.BoxLayout({
            style_class: 'keypop-osd',
            reactive: false,
            track_hover: false,
            visible: false,
            opacity: 0,
        });
        box.set_pivot_point(0.5, 0.5);
        Main.layoutManager.addTopChrome(box);
        this._osd = box;
        this._applyAppearance();
    }

    _appearance() {
        const a = this._config?.appearance ?? DEFAULT_APPEARANCE;
        return {...DEFAULT_APPEARANCE, ...a};
    }

    _applyAppearance() {
        const a = this._appearance();
        const opacity = Math.max(0, Math.min(1, Number(a.opacity) || 0));
        const bg = cssColor(a.bg_color, opacity, '14141a');
        const fg = cssColor(a.text_color, 1, 'ffffff');
        // 浅色背景时边框用深色，深色背景时用浅色
        const m = /^#?([0-9a-f]{6})$/i.exec(String(a.bg_color ?? '').trim());
        const v = m ? parseInt(m[1], 16) : 0x14141a;
        const lum = (0.299 * ((v >> 16) & 0xff) + 0.587 * ((v >> 8) & 0xff) + 0.114 * (v & 0xff)) / 255;
        const border = lum > 0.6 ? 'rgba(0, 0, 0, 0.15)' : 'rgba(255, 255, 255, 0.12)';
        const surface = `
            background-color: ${bg};
            border-radius: ${a.border_radius}px;
            padding: 8px 14px;
            border: 1px solid ${border};
            box-shadow: 0 4px 10px rgba(0, 0, 0, 0.26);`;
        this._osd.set_style(a.keycaps ? 'spacing: 7px;' : surface);
        this._labelStyle = `
            font-size: ${a.font_size}pt;
            font-weight: 600;
            color: ${fg};
            ${a.keycaps ? surface : ''}`;
        for (const label of this._parts)
            label.set_style(this._labelStyle);
    }

    _render(text, combo) {
        const parts = combo && this._appearance().keycaps ? text.split(' + ') : [text];
        while (this._parts.length > parts.length)
            this._parts.pop().destroy();
        parts.forEach((part, index) => {
            if (!this._parts[index]) {
                const label = new St.Label({style: this._labelStyle});
                this._osd.add_child(label);
                this._parts.push(label);
            }
            this._parts[index].text = part;
        });
    }

    _reportMonitors() {
        this._send({type: 'cmd', action: 'osd_ready', monitor: Main.layoutManager.monitors.length});
    }

    _monitor(index) {
        const monitors = Main.layoutManager.monitors;
        return monitors[Math.min(Math.max(index, 0), monitors.length - 1)] ?? null;
    }

    _monitorIndexAt(x, y) {
        const monitors = Main.layoutManager.monitors;
        for (let i = 0; i < monitors.length; i++) {
            const m = monitors[i];
            if (x >= m.x && x < m.x + m.width && y >= m.y && y < m.y + m.height)
                return i;
        }
        return 0;
    }

    /** 把悬浮框放到记忆坐标（相对显示器），并钳制在显示器范围内。 */
    _applyPosition() {
        const position = this._config?.position ?? {x: 640, y: 900, monitor: 0};
        const mon = this._monitor(position.monitor);
        if (!mon)
            return;
        // 用自然尺寸计算：actor 可能尚未分配
        const [, , width, height] = this._osd.get_preferred_size();
        const w = Math.max(0, mon.width - width);
        const h = Math.max(0, mon.height - height);
        const anchor = position.anchor;
        const place = (slot, space) => [Math.min(32, space), space / 2, Math.max(0, space - 32)][slot];
        const grid = Number.isInteger(anchor) && anchor >= 0 && anchor <= 8;
        const x = grid ? place(anchor % 3, w) : position.x;
        const y = grid ? place(Math.floor(anchor / 3), h) : position.y;
        this._osd.set_position(mon.x + Math.round(Math.max(0, Math.min(w, x))),
            mon.y + Math.round(Math.max(0, Math.min(h, y))));
    }

    _hideNow() {
        if (!this._osd || this._dragging)
            return;
        this._osd.remove_all_transitions();
        this._osd.opacity = 0;
        this._osd.hide();
        for (const label of this._parts)
            label.text = '';
    }

    _fadeoutAndHide() {
        const a = this._appearance();
        this._osd.ease({
            opacity: 0,
            delay: a.hide_delay_ms,
            duration: a.fade_duration_ms,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
            onStopped: isFinished => {
                if (isFinished && this._osd && this._osd.opacity === 0)
                    this._osd.hide();
            },
        });
    }

    /** 按键弹出：立即在原位显示并重置淡出动画。 */
    _showKey(text, repeat, combo, test = false) {
        if ((this._paused && !test) || this._dragging || !this._osd || Main.sessionMode.isLocked)
            return;
        this._osd.remove_all_transitions();
        this._render(repeat > 1 ? `${text} ×${repeat}` : text, combo);
        this._osd.opacity = 255;
        this._osd.show();
        this._applyPosition();
        if (this._appearance().animate) {
            this._osd.set_scale(0.90, 0.90);
            this._osd.ease({scale_x: 1, scale_y: 1, duration: 95,
                mode: Clutter.AnimationMode.EASE_OUT_QUAD});
        } else {
            this._osd.set_scale(1, 1);
        }
        this._fadeoutAndHide();
    }

    _release() {
        if (!this._appearance().animate || !this._osd.visible || this._dragging ||
            this._osd.opacity < 255)
            return;
        this._osd.remove_transition?.('scale-x');
        this._osd.remove_transition?.('scale-y');
        this._osd.set_scale(1, 1);
        this._osd.ease({scale_x: 1.04, scale_y: 1.04, duration: 85,
            repeatCount: 1, autoReverse: true, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
    }

    // ------------------------------------------------------------------
    // 拖动定位
    // ------------------------------------------------------------------

    _isZh() {
        const lang = this._config?.language;
        if (lang === 'zh-CN' || lang === 'zh')
            return true;
        if (lang === 'en')
            return false;
        const names = typeof GLib !== 'undefined' ? GLib.get_language_names?.() ?? [] : [];
        const first = names.find(name => name && name !== 'C');
        return Boolean(first?.toLowerCase().startsWith('zh'));
    }

    _t(zh, en) {
        return this._isZh() ? zh : en;
    }

    _setDragging(enabled) {
        if (!this._osd || this._dragging === enabled)
            return;
        this._dragging = enabled;
        if (enabled) {
            this._render(this._t('拖动到想要的位置，松手保存', 'Drag to desired position, release to save'), false);
            this._overlay.set_size(global.screen_width, global.screen_height);
            this._overlay.set_position(0, 0);
            this._overlay.show();
            this._osd.remove_all_transitions();
            this._osd.set_scale(1, 1);
            this._osd.opacity = 255;
            this._applyPosition();
            this._osd.show();
        } else {
            this._dragOffset = null;
            this._overlay.hide();
            this._osd.remove_all_transitions();
            this._fadeoutAndHide();
        }
    }

    _onDragPressed(event) {
        const [x, y] = event.get_coords();
        const [ax, ay] = this._osd.get_transformed_position();
        this._dragOffset = [x - ax, y - ay];
        return Clutter.EVENT_STOP;
    }

    _onDragMotion(event) {
        if (!this._dragOffset)
            return Clutter.EVENT_PROPAGATE;
        const [x, y] = event.get_coords();
        this._osd.set_position(
            Math.round(x - this._dragOffset[0]),
            Math.round(y - this._dragOffset[1]));
        return Clutter.EVENT_STOP;
    }

    _onDragReleased(event) {
        if (!this._dragOffset)
            return Clutter.EVENT_PROPAGATE;
        this._dragOffset = null;
        // 以悬浮框中心所在显示器为基准，发回相对坐标
        const [ax, ay] = this._osd.get_transformed_position();
        const index = this._monitorIndexAt(
            ax + this._osd.width / 2, ay + this._osd.height / 2);
        const mon = Main.layoutManager.monitors[index];
        this._send({
            type: 'cmd',
            action: 'save_position',
            x: Math.round(ax - mon.x),
            y: Math.round(ay - mon.y),
            monitor: index,
        });
        // 主程序 保存后会广播 state.dragging=false / ui_cmd，由那边退出拖动模式
        return Clutter.EVENT_STOP;
    }

    // ------------------------------------------------------------------
    // Socket
    // ------------------------------------------------------------------

    _socketPath() {
        const runtimeDir = GLib.getenv('XDG_RUNTIME_DIR') ??
            `/tmp/keypop-${GLib.get_user_name()}`;
        return GLib.build_filenamev([runtimeDir, SOCKET_NAME]);
    }

    _connect() {
        if (this._reconnectSource) {
            GLib.Source.remove(this._reconnectSource);
            this._reconnectSource = 0;
        }
        if (!this._cancellable)
            return;

        const client = new Gio.SocketClient();
        try {
            // 本机 Unix Socket，同步连接立即返回
            this._connection = client.connect(
                Gio.UnixSocketAddress.new(this._socketPath()), this._cancellable);
        } catch (e) {
            this._scheduleReconnect();
            return;
        }

        this._output = this._connection.get_output_stream();
        this._input = new Gio.DataInputStream({
            base_stream: this._connection.get_input_stream(),
        });
        this._delay = RETRY_MIN_MS;
        this._reportMonitors();
        this._readLine();
    }

    _disconnect() {
        this._setDragging(false);
        this._hideNow();
        if (this._connection) {
            try {
                this._connection.close(null);
            } catch (e) {
                // 已关闭
            }
            this._connection = null;
        }
        this._input = null;
        this._output = null;
    }

    _scheduleReconnect() {
        this._disconnect();
        if (this._reconnectSource || !this._cancellable)
            return;
        const delay = this._delay;
        this._delay = Math.min(30000, delay * 2);
        this._reconnectSource = GLib.timeout_add(
            GLib.PRIORITY_DEFAULT, delay, () => {
                this._reconnectSource = 0;
                this._connect();
                return GLib.SOURCE_REMOVE;
            });
    }

    _readLine() {
        this._input.read_line_async(
            GLib.PRIORITY_DEFAULT, this._cancellable, (stream, res) => {
                if (stream !== this._input)
                    return;
                let bytes;
                try {
                    [bytes] = stream.read_line_finish(res);
                } catch (e) {
                    if (this._cancellable && !this._cancellable.is_cancelled())
                        this._scheduleReconnect();
                    return;
                }
                if (!bytes || bytes.length === 0) {
                    // EOF：主程序 已退出
                    this._scheduleReconnect();
                    return;
                }
                this._onMessage(new TextDecoder().decode(bytes));
                this._readLine();
            });
    }

    _send(obj) {
        if (!this._output)
            return;
        try {
            const data = new TextEncoder().encode(`${JSON.stringify(obj)}\n`);
            this._output.write_bytes(new GLib.Bytes(data), this._cancellable);
        } catch (e) {
            // 下一轮读取会发现断开并重连
        }
    }

    _onMessage(line) {
        let msg;
        try {
            msg = JSON.parse(line);
        } catch (e) {
            return;
        }
        switch (msg.type) {
            case 'key':
                this._showKey(msg.text, msg.repeat ?? 1, msg.kind === 'combo');
                break;
            case 'release':
                this._release();
                break;
            case 'test':
                this._showKey('Ctrl + C', 1, true, true);
                this._release();
                break;
            case 'state':
                this._paused = Boolean(msg.paused);
                if (this._paused)
                    this._hideNow();
                this._setDragging(Boolean(msg.dragging));
                break;
            case 'ui_cmd':
                if (msg.action === 'set_drag_mode')
                    this._setDragging(Boolean(msg.enabled));
                break;
            case 'config':
                this._config = msg;
                this._applyAppearance();
                if (this._dragging)
                    this._applyPosition();
                break;
        }
    }
}
