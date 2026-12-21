import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App.js'
import { installLlamaBridge } from './tauri/llamaMock.js'
import './index.css'

// Electron's preload already set window.llama. Tauri has no preload, so the
// Phase 0 mock fills the same interface before React mounts.
installLlamaBridge()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>
)
