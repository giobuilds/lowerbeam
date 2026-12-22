import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App.js'
import { installLlamaBridge } from './tauri/installBridge.js'
import { startTheme } from './theme.js'
import './index.css'

// Pick the Tauri adapter or the mock before React mounts, so the page never
// sees a missing bridge.
installLlamaBridge()
// Paint the saved theme (dark until it arrives) before the first render.
startTheme()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>
)
