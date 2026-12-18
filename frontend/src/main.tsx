import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { BrowserRouter } from './router'
import App from './App'
import './styles.css'
import './invite.css'

const client = new QueryClient({ defaultOptions:{queries:{staleTime:15_000,retry:1,refetchOnWindowFocus:false}} })
createRoot(document.getElementById('root')!).render(
  <StrictMode><QueryClientProvider client={client}><BrowserRouter><App /></BrowserRouter></QueryClientProvider></StrictMode>,
)
