import assert from 'node:assert/strict'
import type { GpuDevice, GpuSensor } from '@shared/types.js'
import {
  NVIDIA_SMI_FIELDS,
  assignSensors,
  decideLimit,
  formatGpuReadout,
  parseCsvLine,
  parseNvidiaSmi,
  parsePciId,
  parsePpDpm
} from '@shared/gpuReadout.js'

let n = 0
const ok = (message: string, fn?: () => void): void => {
  fn?.()
  n++
  console.log('  ok', message)
}

const device = (id: string, totalMiB: number): GpuDevice => ({
  id,
  name: id,
  totalMiB,
  freeMiB: totalMiB
})

function smiRow(values: Record<(typeof NVIDIA_SMI_FIELDS)[number], string>): string {
  return NVIDIA_SMI_FIELDS.map((field) => values[field]).join(', ')
}

const QUIET: Record<(typeof NVIDIA_SMI_FIELDS)[number], string> = {
  'temperature.gpu': '45',
  'power.draw': '30.00',
  'power.limit': '170.00',
  'clocks.sm': '210',
  'clocks.max.sm': '1830',
  'clocks_event_reasons.sw_power_cap': 'Not Active',
  'clocks_event_reasons.hw_thermal_slowdown': 'Not Active',
  'pci.vendor_id': '0x10DE',
  'pci.device_id': '0x2504',
  'memory.total': '8192',
  name: 'NVIDIA GeForce RTX 3060'
}

console.log('pci ids')
ok('normalises a padded id', () => {
  assert.equal(parsePciId('0x000073FF\n'), '0x73ff')
  assert.equal(parsePciId('1002'), '0x1002')
  assert.equal(parsePciId('nope'), null)
  assert.equal(parsePciId(null), null)
})

console.log('pp_dpm')
ok('the starred level is the current clock and the highest is the maximum', () => {
  assert.deepEqual(parsePpDpm('0: 500Mhz\n1: 2044Mhz *\n'), { current: 2044, max: 2044 })
})
ok('without a star the current clock is unknown', () => {
  assert.deepEqual(parsePpDpm('0: 500MHz\n1: 2000MHz\n'), { current: null, max: 2000 })
})
ok('an empty clock file is not a maximum', () => {
  assert.deepEqual(parsePpDpm(''), { current: null, max: null })
  assert.deepEqual(parsePpDpm(null), { current: null, max: null })
})

console.log('limits')
ok('power at 97 percent of the cap is the power limit', () => {
  const at = decideLimit({
    tempC: 60, junctionC: 70, tempLimitC: 100, junctionLimitC: 110,
    powerW: 97, powerLimitW: 100, thermalFlag: false, powerFlag: false
  })
  const under = decideLimit({
    tempC: 60, junctionC: 70, tempLimitC: 100, junctionLimitC: 110,
    powerW: 96, powerLimitW: 100, thermalFlag: false, powerFlag: false
  })
  assert.equal(at, 'power')
  assert.equal(under, null)
})
ok('a hotspot within 2 degrees of its own critical temperature is the temperature limit', () => {
  const hot = decideLimit({
    tempC: 70, junctionC: 108, tempLimitC: 100, junctionLimitC: 110,
    powerW: 40, powerLimitW: 100, thermalFlag: false, powerFlag: false
  })
  assert.equal(hot, 'temperature')
})
ok('a warm hotspot is not compared with the edge limit', () => {
  const fine = decideLimit({
    tempC: 99, junctionC: 90, tempLimitC: 100, junctionLimitC: 110,
    powerW: 40, powerLimitW: 100, thermalFlag: false, powerFlag: false
  })
  assert.equal(fine, null)
})
ok('a driver flag names the limit even when the numbers are under it', () => {
  assert.equal(decideLimit({
    tempC: 70, junctionC: null, tempLimitC: null, junctionLimitC: null,
    powerW: 40, powerLimitW: 100, thermalFlag: true, powerFlag: true
  }), 'temperature-and-power')
})
ok('an idle low clock is not a limit', () => {
  assert.equal(decideLimit({
    tempC: 40, junctionC: null, tempLimitC: 100, junctionLimitC: null,
    powerW: 8, powerLimitW: 100, thermalFlag: false, powerFlag: false
  }), null)
})

console.log('nvidia-smi')
ok('reads one quiet card', () => {
  const [sensor] = parseNvidiaSmi(smiRow(QUIET))
  assert.ok(sensor)
  assert.equal(sensor.vendor, 'nvidia')
  assert.equal(sensor.vendorId, '0x10de')
  assert.equal(sensor.deviceId, '0x2504')
  assert.equal(sensor.name, 'NVIDIA GeForce RTX 3060')
  assert.equal(sensor.vramMiB, 8192)
  assert.equal(sensor.tempC, 45)
  assert.equal(sensor.powerW, 30)
  assert.equal(sensor.powerLimitW, 170)
  assert.equal(sensor.clockMHz, 210)
  assert.equal(sensor.clockMaxMHz, 1830)
  assert.equal(sensor.limit, null)
  assert.equal(sensor.id, 'nvidia0')
})
ok('a quoted name may contain a comma', () => {
  const line = '62, 99, 100, 1200, 1800, Active, Not Active, 0x10DE, 0x2484, 8192, "GeForce RTX 3060, Laptop"'
  const [sensor] = parseNvidiaSmi(line)
  assert.equal(sensor?.name, 'GeForce RTX 3060, Laptop')
  assert.equal(sensor?.limit, 'power')
})
ok('Not Active is not a limit, and N/A leaves that figure out', () => {
  const [sensor] = parseNvidiaSmi(smiRow({ ...QUIET, 'power.draw': '[N/A]', 'power.limit': '[Not Supported]' }))
  assert.equal(sensor?.powerW, null)
  assert.equal(sensor?.powerLimitW, null)
  assert.equal(sensor?.tempC, 45)
  assert.equal(sensor?.limit, null)
})
ok('a thermal flag is the temperature limit', () => {
  const [sensor] = parseNvidiaSmi(smiRow({ ...QUIET, 'clocks_event_reasons.hw_thermal_slowdown': 'Active' }))
  assert.equal(sensor?.limit, 'temperature')
})
ok('a line of N/A is not a card', () => {
  const blank = NVIDIA_SMI_FIELDS.map(() => '[N/A]').join(', ')
  assert.deepEqual(parseNvidiaSmi(`${blank}\n`), [])
})
ok('two rows keep nvidia-smi order', () => {
  const text = `${smiRow(QUIET)}\n${smiRow({ ...QUIET, 'pci.device_id': '0x2204', 'memory.total': '10240' })}`
  const sensors = parseNvidiaSmi(text)
  assert.deepEqual(sensors.map((s) => s.id), ['nvidia0', 'nvidia1'])
  assert.equal(sensors[1]?.vramMiB, 10240)
})

console.log('csv')
ok('a doubled quote inside quotes is a quote', () => {
  assert.deepEqual(parseCsvLine('"say ""hi""", 1'), ['say "hi"', '1'])
})

console.log('wording')
const sample = (over: Partial<GpuSensor>): GpuSensor => ({
  id: 'card0', vendor: 'amd', vendorId: '0x1002', deviceId: '0x73ff', name: null,
  vramMiB: 8176, tempC: 61, junctionC: 78, powerW: 78.5, powerLimitW: 100,
  clockMHz: 1850, clockMaxMHz: 2044, limit: null, ...over
})
ok('shows edge, hotspot, power against the cap, and clock against the maximum', () => {
  assert.equal(formatGpuReadout(sample({})).figures, '61°C, hotspot 78°C · 78.5 / 100 W · 1850 / 2044 MHz')
  assert.equal(formatGpuReadout(sample({})).note, null)
})
ok('a hotspot within 3 degrees of the edge is just the edge temperature', () => {
  assert.equal(formatGpuReadout(sample({ tempC: 78, junctionC: 80 })).figures.startsWith('78°C ·'), true)
})
ok('uses the hotspot when the edge was not reported', () => {
  assert.equal(formatGpuReadout(sample({ tempC: null, junctionC: 80 })).figures.startsWith('80°C ·'), true)
})
ok('names the limit in words', () => {
  assert.equal(formatGpuReadout(sample({ limit: 'power' })).note, 'At its power limit')
  assert.equal(formatGpuReadout(sample({ limit: 'temperature' })).note, 'At its temperature limit')
  assert.equal(formatGpuReadout(sample({ limit: 'temperature-and-power' })).note, 'At its temperature and power limits')
})
ok('omits a figure the driver did not report', () => {
  assert.equal(
    formatGpuReadout(sample({ junctionC: null, powerW: null, powerLimitW: null, clockMaxMHz: null })).figures,
    '61°C · 1850 MHz'
  )
})

console.log('pairing')
ok('pairs a card whose VRAM is a few MiB off and refuses a different card', () => {
  const sensors: GpuSensor[] = [sample({}), sample({ id: 'card1', vramMiB: 4096, deviceId: '0x164e' })]
  const paired = assignSensors([device('Vulkan0', 8192), device('Vulkan1', 4096)], sensors)
  assert.equal(paired[0]?.id, 'card0')
  assert.equal(paired[1]?.id, 'card1')
  const far = assignSensors([device('Vulkan0', 2048)], [sample({})])
  assert.equal(far[0], null)
})
ok('identical cards keep list order', () => {
  const sensors = [sample({ id: 'card0' }), sample({ id: 'card1' })]
  const paired = assignSensors([device('Vulkan0', 8176), device('Vulkan1', 8176)], sensors)
  assert.deepEqual(paired.map((s) => s?.id), ['card0', 'card1'])
})
ok('a sensor with no VRAM figure is used only when it is the only card', () => {
  const lone = sample({ vramMiB: null })
  assert.equal(assignSensors([device('Vulkan0', 8176)], [lone])[0]?.id, 'card0')
  assert.deepEqual(assignSensors([device('Vulkan0', 8176), device('Vulkan1', 4096)], [lone]), [null, null])
})


console.log(`\n${n} assertions passed`)
