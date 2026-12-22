import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App.js'
import { installLlamaBridge } from './tauri/installBridge.js'
import './index.css'

// Pick the Tauri adapter or the mock before React mounts, so the page never
// sees a missing bridge.
installLlamaBridge()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>
)
