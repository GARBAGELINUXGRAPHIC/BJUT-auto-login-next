import { createApp } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import 'apptify/style.css'
import App from './App.vue'
import './style.css'

async function mount() {
  if (import.meta.env.DEV && !isTauri() && new URLSearchParams(location.search).has('preview')) {
    const { installPreview } = await import('./preview')
    installPreview()
  }
  createApp(App).mount('#app')
}
void mount()
