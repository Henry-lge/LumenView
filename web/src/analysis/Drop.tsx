import { type CSSProperties, type KeyboardEvent, type ReactNode, useLayoutEffect, useRef, useState } from 'react'
import { useAway } from '../away'

interface Props {
  label: string
  className?: string
  /** What the button shows. */
  button: (open: boolean) => ReactNode
  title?: string
  width: number
  /** Which side of the button it lines up with. */
  side?: 'left' | 'right'
  onOpen?: () => void
  children: (close: () => void) => ReactNode
}

/** A menu above everything, as the page scrolls and would cut it off. */
export function Drop({ label, className = '', button, title, width, side = 'left', onOpen, children }: Props) {
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const menu = useRef<HTMLDivElement>(null)
  const [at, setAt] = useState<CSSProperties>({})
  useLayoutEffect(() => {
    const list = menu.current
    if (!open || !list) return
    list.showPopover?.()
    const from = box.current!.getBoundingClientRect()
    const page = list.ownerDocument.documentElement
    const room = page.clientHeight - from.bottom - 16
    const up = room < Math.min(list.scrollHeight, 260) && from.top > room
    setAt({
      left: Math.max(8, Math.min(side === 'left' ? from.left : from.right - width, page.clientWidth - width - 8)),
      ...(up ? { bottom: page.clientHeight - from.top + 6, maxHeight: from.top - 14 } : { top: from.bottom + 6, maxHeight: room }),
    })
    list.querySelector<HTMLElement>('button:not(:disabled), input')?.focus({ preventScroll: true })
  }, [open, box, side, width])
  const close = () => {
    setOpen(false)
    box.current?.querySelector('button')?.focus()
  }
  const walk = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
    e.preventDefault()
    const all = [...menu.current!.querySelectorAll<HTMLElement>('button:not(:disabled)')]
    const next = all.indexOf(document.activeElement as HTMLElement) + (e.key === 'ArrowDown' ? 1 : -1)
    all[(next + all.length) % all.length]?.focus()
  }
  return (
    <div className={`analysis-drop ${className} ${open ? 'open' : ''}`} ref={box}>
      <button type="button" aria-label={label} aria-expanded={open} aria-haspopup="true" title={title} onClick={() => { if (!open) onOpen?.(); setOpen(!open) }}>{button(open)}</button>
      {open && <div className="menu" ref={menu} popover="manual" role="group" aria-label={label} style={{ width, ...at }} onKeyDown={walk}>{children(close)}</div>}
    </div>
  )
}
