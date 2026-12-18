import { ReactElement, ReactNode, useEffect } from 'react'
import {
  Link as WouterLink,
  Redirect,
  Route as WouterRoute,
  Switch,
  useLocation as useWouterLocation,
  useParams as useWouterParams,
} from 'wouter'

export function BrowserRouter({children}:{children:ReactNode}) { return <>{children}</> }

export function Link({to,className,children}:{to:string;className?:string;children:ReactNode}) {
  return <WouterLink href={to} className={className}>{children}</WouterLink>
}

export function NavLink({to,end,className,children}:{to:string;end?:boolean;className?:string|((state:{isActive:boolean})=>string);children:ReactNode}) {
  const [path] = useWouterLocation()
  const isActive = end ? path === to : path === to || path.startsWith(`${to}/`)
  const resolved = typeof className === 'function' ? className({isActive}) : className
  return <WouterLink href={to} className={resolved}>{children}</WouterLink>
}

export function Routes({children}:{children:ReactNode}) { return <Switch>{children}</Switch> }
export function Route({path,element}:{path:string;element:ReactElement}) { return <WouterRoute path={path}>{element}</WouterRoute> }

export function Navigate({to,replace=false}:{to:string;replace?:boolean}) {
  const [,navigate] = useWouterLocation()
  useEffect(() => navigate(to,{replace}),[navigate,replace,to])
  return <Redirect to={to}/>
}

export function useLocation() { const [pathname] = useWouterLocation(); return {pathname} }
export function useNavigate() { const [,navigate] = useWouterLocation(); return navigate }
export function useParams<T extends Record<string,string|undefined> = Record<string,string|undefined>>() { return useWouterParams<T>() }
