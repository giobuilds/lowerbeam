import assert from 'node:assert/strict'
import { isWebServer, isInherited, parseEnvLines, serverEnv, unseenPaths } from '@shared/mcpEnv.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

console.log('a server inherits the basics and nothing else')
{
  const base = { PATH: '/usr/bin', HOME: '/home/me', LANG: 'en_GB.UTF-8', LC_ALL: 'C', XDG_CONFIG_HOME: '/home/me/.config', TMPDIR: '/tmp', GITHUB_TOKEN: 'ghp_x', AWS_SECRET_ACCESS_KEY: 'k', SSH_AUTH_SOCK: '/run/agent', DBUS_SESSION_BUS_ADDRESS: 'unix:x', UNSET: undefined }
  const env = serverEnv(base)
  assert.deepEqual(Object.keys(env).sort(), ['HOME', 'LANG', 'LC_ALL', 'PATH', 'TMPDIR', 'XDG_CONFIG_HOME']); ok('tokens, the ssh agent and the session bus are left behind')
  const own = serverEnv(base, { GITHUB_TOKEN: 'for-this-server', PATH: '/opt/bin' })
  assert.equal(own['GITHUB_TOKEN'], 'for-this-server'); assert.equal(own['PATH'], '/opt/bin'); ok('what its config names is added, and wins')
  assert.ok(isInherited('LC_TIME') && !isInherited('LCX') && !isInherited('PATHX')); ok('patterns match by prefix only where they say so')
}

console.log('\nthe environment as typed in the settings')
{
  assert.deepEqual(parseEnvLines('A=1\n\n# note\nB = two=2\n'), { env: { A: '1', B: ' two=2' } }); ok('NAME=value lines, blanks and comments skipped, the value kept as typed')
  assert.ok('problem' in parseEnvLines('just words')); ok('a line that is not NAME=value is a problem')
  assert.ok('problem' in parseEnvLines('1BAD=x')); ok('and so is a name no shell would accept')
}

console.log('\nheaders for a server on the web')
{
  const typed = 'Authorization: Bearer a=b:c\nX-Api-Key=k\n'
  assert.deepEqual(parseEnvLines(typed, true), { env: { Authorization: 'Bearer a=b:c', 'X-Api-Key': 'k' } }); ok('either way of writing one is read, and the value is kept whole')
  assert.ok('problem' in parseEnvLines(typed)); ok('an environment still takes only NAME=value')
  assert.ok(isWebServer('https://example.com/mcp') && isWebServer(' HTTP://localhost:1/mcp') && !isWebServer('npx https-server')); ok('a web address is told from a command')
}
console.log('a server in the sandbox is told of a folder it cannot see')
{
  const args = ['-y', 'server@1', '/home/me/notes/', '/home/me/notes', '/home/me/notes-old', '--root=/x', '/']
  assert.deepEqual(unseenPaths(args, []), ['/home/me/notes', '/home/me/notes-old']); ok('each full path is named once')
  assert.deepEqual(unseenPaths(args, [{ path: '/home/me/notes' }]), ['/home/me/notes-old']); ok('a folder does not cover one whose name begins the same')
  assert.deepEqual(unseenPaths(args, [{ path: '/home/me' }]), []); ok('a folder covers what is in it')
}

console.log(`\n${n} assertions passed`)
