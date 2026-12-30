import { createContext, type ReactNode, use } from 'react'
import { createPortal } from 'react-dom'

export const Head = createContext<HTMLElement | null>(null)

/** Buttons, tabs or a search beside the title of the page of the options it is in. */
export function OptionHead({ children }: { children: ReactNode }) {
  const at = use(Head)
  return at && createPortal(children, at)
}
