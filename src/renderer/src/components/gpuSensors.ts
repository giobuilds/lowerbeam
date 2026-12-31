import { useEffect, useState } from 'react'
import type { GpuSensor } from '@shared/types.js'

/** nvidia-smi is a process, so this is a couple of seconds rather than a frame. */
const POLL_MS = 2000

/** Temperature, power and clock of each card, read again and again while the page is open. */
export function useGpuSensors(): GpuSensor[] {
  const [sensors, setSensors] = useState<GpuSensor[]>([])
  useEffect(() => {
    let stop = false
    let busy = false
    const tick = (): void => {
      if (busy) return
      busy = true
      void window.llama.gpu
        .sensors()
        .then((next) => {
          if (!stop) setSensors(next)
        })
        .catch(() => {
          // A missing reading leaves the memory line as it was.
        })
        .finally(() => {
          busy = false
        })
    }
    tick()
    const id = window.setInterval(tick, POLL_MS)
    return () => {
      stop = true
      window.clearInterval(id)
    }
  }, [])
  return sensors
}
