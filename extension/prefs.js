// SPDX-License-Identifier: MIT
/**
 * Keypop 扩展设置页（GNOME 45+，libadwaita）。
 * 所有设置都在 keypop-gui 控制面板里，这里只提供一个启动按钮。
 */

import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';
import {ExtensionPreferences, gettext as _} from 'resource:///org/gnome/ShellExtensions/js/extensions/prefs.js';

const BIN_NAME = 'keypop-gui';

function isZh() {
    const names = GLib.get_language_names?.() ?? [];
    const first = names.find(name => name && name !== 'C');
    return Boolean(first?.toLowerCase().startsWith('zh'));
}

function t(zh, en) {
    return isZh() ? zh : en;
}

export default class KeypopPrefs extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        this._window = window;

        const page = new Adw.PreferencesPage();
        const group = new Adw.PreferencesGroup({
            title: t('Keypop 控制面板', 'Keypop Control Panel'),
            description: t(
                '显示模式、外观、弹出位置与实时按键流都在控制面板里调整，修改会同步到悬浮框。',
                'Mode, appearance, position, and recent keys are configured in keypop-gui and synced to the overlay.',
            ),
        });
        this._row = new Adw.ActionRow({
            title: t('打开 keypop-gui', 'Open keypop-gui'),
            subtitle: t(
                '未安装时请先编译并安装：./packaging/install.sh',
                'If not installed yet, run: ./packaging/install.sh',
            ),
        });
        const button = new Gtk.Button({
            label: t('启动', 'Launch'),
            valign: Gtk.Align.CENTER,
            css_classes: ['suggested-action'],
        });
        button.connect('clicked', () => this._launch());
        this._row.add_suffix(button);

        group.add(this._row);
        page.add(group);
        window.add(page);
    }

    _findBinary() {
        const path = GLib.find_program_in_path(BIN_NAME);
        if (path)
            return path;
        const local = GLib.build_filenamev([GLib.get_home_dir(), '.local', 'bin', BIN_NAME]);
        return GLib.file_test(local, GLib.FileTest.EXISTS) ? local : null;
    }

    _launch() {
        const bin = this._findBinary();
        if (!bin) {
            this._window.add_toast(new Adw.Toast({
                title: t('未找到 keypop-gui，请先编译安装', 'keypop-gui not found. Build and install it first.'),
            }));
            this._row.subtitle = t(
                '未找到 keypop-gui：请执行 ./packaging/install.sh，或放到 ~/.local/bin',
                'keypop-gui not found: run ./packaging/install.sh or place it in ~/.local/bin',
            );
            return;
        }
        try {
            const launcher = Gio.SubprocessLauncher.new(Gio.SubprocessFlags.NONE);
            launcher.spawnv([bin]);
        } catch (e) {
            this._window.add_toast(new Adw.Toast({title: e.message}));
        }
    }
}
