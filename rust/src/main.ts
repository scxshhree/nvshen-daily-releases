import { createApp } from 'vue'
import App from './App.vue'
import './style.css'
import './workspace.css'
import { applyUiTokens } from './ui-theme'

applyUiTokens(document.documentElement)
createApp(App).mount('#app')
