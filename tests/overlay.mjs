// 用模拟 Shell 运行扩展的消息、布局和键帽逻辑，不需要访问桌面。
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';

const monitors = [
    {x: 0, y: 0, width: 1000, height: 700},
    {x: -800, y: 60, width: 800, height: 600},
];
const shell = {layoutManager: {monitors}, sessionMode: {isLocked: false}};
class Label {
    destroy() {}
    set_style() {}
}
const source = readFileSync('extension/extension.js', 'utf8')
    .replace(/^import .*$/gm, '').replace('export default class', 'class');
const Extension = vm.runInNewContext(source + '\nKeypopExtension', {
    Main: shell, St: {Label}, Clutter: {AnimationMode: {}}, Extension: class {},
});
const ext = new Extension();
const effects = [];
const osd = {
    get_preferred_size: () => [0, 0, 100, 50],
    set_position(x, y) { this.position = [x, y]; },
    show() { this.visible = true; },
    hide() { this.visible = false; },
    set_style() {}, set_scale() {}, add_child() {}, remove_all_transitions() {},
    ease(effect) { effects.push(effect); },
};
Object.assign(ext, {_osd: osd, _parts: [], _paused: false, _dragging: false});
const send = msg => ext._onMessage(JSON.stringify(msg));
for (let i = 0; i < 9; ++i) {
    send({type: 'config', appearance: {keycaps: true, animate: true},
        position: {monitor: 1, anchor: i}});
    send({type: 'test'});
    assert.deepEqual(osd.position, [[-768, -450, -132][i % 3], [92, 335, 578][Math.floor(i / 3)]]);
    assert.equal(ext._parts.length, 2);
}
assert(effects.some(effect => effect.autoReverse));
send({type: 'config', position: {monitor: 0, x: 4000, y: -20}, appearance: {keycaps: false}});
send({type: 'key', text: 'Ctrl + C', kind: 'combo'});
assert.deepEqual(osd.position, [900, 0]);
assert.equal(ext._parts.length, 1);
send({type: 'state', paused: true, dragging: false});
send({type: 'key', text: 'sample'});
assert.equal(osd.visible, false);
send({type: 'test'});
assert.equal(ext._parts[0].text, 'Ctrl + C');
ext._hideNow();
shell.sessionMode.isLocked = true;
send({type: 'test'});
assert.equal(osd.visible, false);
console.log('弹窗布局、键帽、动画与暂停逻辑测试通过');
