// Exercise boru-wf-ipc over a local Wayfire protocol fixture, then evaluate the
// JavaScript bindings from both panels. No compositor or live session required.
import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { resolve } from 'node:path'
import { promisify } from 'node:util'
import { runInNewContext } from 'node:vm'

const qml = name => readFileSync(new URL(
  `../iso-profile/airootfs/etc/boru-os/quickshell/${name}.qml`, import.meta.url
), 'utf8')
const bridge = qml('WayfireBridge')
const top = qml('TopBar')
const left = qml('LeftPanel')
const binary = resolve(process.env.CARGO_TARGET_DIR || 'apps/target',
  process.env.PROFILE || 'debug', 'boru-core')
const dir = mkdtempSync(resolve(tmpdir(), 'boru-panels-'))
const socketPath = resolve(dir, 'wf.socket')
const screen = { id: 1, name: 'DP-1', workspace: { x: 0, y: 0 } }
const view = { id: 7, 'app-id': 'boru-web', title: 'Sekme 1',
  'output-id': 1, workspace: { x: 0, y: 0 }, fullscreen: false }
const replies = {
  'window-rules/list-outputs': [screen],
  'window-rules/get-focused-output': { info: screen },
  'window-rules/list-views': [view],
  'window-rules/get-focused-view': { info: view }
}
const server = createServer(socket => {
  let input = Buffer.alloc(0)
  socket.on('data', chunk => {
    input = Buffer.concat([input, chunk])
    if (input.length < 4 || input.length < 4 + input.readUInt32LE()) return
    const { method } = JSON.parse(input.subarray(4))
    assert.ok(Object.hasOwn(replies, method), method)
    const data = Buffer.from(JSON.stringify(replies[method]))
    const header = Buffer.alloc(4)
    header.writeUInt32LE(data.length)
    socket.end(Buffer.concat([header, data]))
  })
})

const root = { eventTick: 0 }
const functions = bridge.match(/^    function \w+\([^)]*\) \{[\s\S]*?^    \}/gm)
const api = { root }
runInNewContext(functions.join('\n'), api)
function binding(source, name, context) {
  const line = source.split('\n').find(s => s.trim().startsWith(name + ':'))
  assert.ok(line, name)
  return runInNewContext(line.slice(line.indexOf(':') + 1), context)
}
async function check(title, fullscreen) {
  view.title = title
  const { stdout } = await promisify(execFile)(binary, ['boru-wf-ipc', 'state'], {
    env: { ...process.env, WAYFIRE_SOCKET: socketPath }, timeout: 6000
  })
  api.applyStateJson(stdout)
  assert.equal(api.activeWindowTitle(), title)
  assert.equal(api.activeWorkspaceIdForScreen(screen), screen.workspace.x + 1)
  const context = { root: { screen }, Theme: { topBarHeight: 32 }, WayfireBridge: api }
  context.isFullscreen = binding(top, 'readonly property bool isFullscreen', context)
  assert.equal(binding(top, 'visible', context), !fullscreen)
  const zone = binding(top, 'exclusiveZone', context)
  assert.equal(zone, fullscreen ? 0 : context.Theme.topBarHeight)
  assert.equal(binding(left, 'margins.top', context), zone)
  assert.equal(binding(left, 'exclusiveZone', context), 0)
  console.log('PASS', title, 'top/left offset', zone)
}

try {
  await new Promise((ok, fail) => server.once('error', fail).listen(socketPath, ok))
  await check('Sekme 1', false)
  view.fullscreen = true
  await check('Sekme 2', true)
  screen.workspace.x = 1
  await check('Diğer çalışma alanı', false)
  screen.workspace.x = 0
  view.minimized = true
  await check('Simge durumunda', false)
  api.applyStateJson('{"partial"')
  assert.equal(root.eventTick, 4)
} finally {
  server.close()
  rmSync(dir, { recursive: true, force: true })
}
