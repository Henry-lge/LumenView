import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react'

/** For menus: a click elsewhere or Escape closes them. Returns what belongs to the menu. */
export function useAway(open: boolean, close: () => void): RefObject<HTMLDivElement | null> {
  const box = useRef<HTMLDivElement>(null)
  const latest = useRef(close)
  latest.current = close
  useEffect(() => {
    if (!open) return
    // It can be in a window of its own, see `Windows.tsx`, with its own classes too.
    const page = box.current?.ownerDocument.defaultView ?? window
    const away = (e: Event) => {
      if ('key' in e ? e.key !== 'Escape' : box.current?.contains(e.target as Node)) return
      // The focus must not get lost with the menu.
      if ('key' in e && box.current?.contains(document.activeElement)) box.current.querySelector('button')?.focus()
      latest.current()
    }
    page.addEventListener('pointerdown', away)
    page.addEventListener('keydown', away)
    return () => {
      page.removeEventListener('pointerdown', away)
      page.removeEventListener('keydown', away)
    }
  }, [open])
  return box
}

/**
 * The caret of the focused field goes behind what is already in it. WebKitGTK
 * puts it in front, and the next letters would land before the first one.
 */
export function caretToEnd(focused: Element | null = document.activeElement) {
  // Fields for numbers and dates have no caret that a page may move.
  if (!(focused instanceof HTMLInputElement) || focused.selectionStart === null) return
  // Text that is selected as a whole gets replaced, that is fine.
  if (focused.selectionStart === focused.selectionEnd) focused.setSelectionRange(focused.value.length, focused.value.length)
}

/** For dialogs that are there as long as they are open. The focus goes to `first`, and back to where it was at the end. */
export function useModal(first?: string): RefObject<HTMLDialogElement | null> {
  const box = useRef<HTMLDialogElement>(null)
  // A layout effect ends before the element leaves the page. Later the browser could not give the focus back.
  useLayoutEffect(() => {
    const dialog = box.current!
    dialog.showModal()
    if (first) dialog.querySelector<HTMLElement>(first)?.focus()
    caretToEnd()
    return () => dialog.close()
  }, [first])
  return box
}
