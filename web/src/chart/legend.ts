import { t } from '../strings'
import { price as format } from '../format'
import { digitsFor } from './scale'
import { legendValues, type StudyState } from './study'
import type { Area, TimeView } from './view'

/** Titles, values and buttons of the studies in one area. Real elements, so they work with the keyboard. */
export class Legend {
  readonly element = document.createElement('div')
  private rows = new Map<string, { row: HTMLElement; title: HTMLElement; values: HTMLElement; note: HTMLElement; remarks: HTMLElement; said: string; status: HTMLElement; empty: HTMLElement; eye: HTMLButtonElement | null }>()

  constructor(private toggle: (s: StudyState) => void) {
    this.element.className = 'chart-legend'
  }

  add(s: StudyState) {
    const row = document.createElement('div')
    const [title, values, note, remarks, status] = ['title', 'values', 'source', 'remarks', 'status'].map((name) => {
      const span = document.createElement('span')
      span.className = name
      return span
    }) as [HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement]
    const button = (label: string, icon: string, run: () => void) => {
      const b = document.createElement('button')
      b.type = 'button'
      b.title = label
      b.setAttribute('aria-label', label)
      b.innerHTML = `<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.3" aria-hidden="true">${icon}</svg>`
      b.onclick = run
      return b
    }
    const { onSettings, onRemove, onVisible } = s.options
    row.classList.toggle('noted', s.options.note !== undefined)
    const eye = onVisible ? button(t.chart.hide, icons.eye, () => this.toggle(s)) : null
    row.append(title, values, note, remarks, status)
    const badge = document.createElement('em')
    badge.className = 'badge'
    note.append(document.createElement('span'), badge)
    if (eye) row.append(eye)
    if (onSettings) row.append(button(t.chart.settings, s.options.note === undefined ? icons.settings : icons.gear, onSettings))
    if (onRemove) row.append(button(t.chart.remove, icons.remove, onRemove))
    const empty = document.createElement('div')
    empty.className = 'empty'
    empty.hidden = true
    this.element.append(row, empty)
    this.rows.set(s.options.id, { row, title, values, note, remarks, said: '', status, empty, eye })
  }

  remove(id: string) {
    this.rows.get(id)?.row.remove()
    this.rows.get(id)?.empty.remove()
    this.rows.delete(id)
  }

  /** What the rows say, for pictures. */
  words(): { text: string; color?: string }[][] {
    return [...this.rows.values()].filter((r) => !r.row.hidden && !r.row.classList.contains('hidden')).map((r) => [
      { text: r.title.textContent! },
      ...[...r.remarks.children].filter((x) => x.querySelector('b')?.textContent).map((x) => ({ text: x.textContent!.replace(x.querySelector('b')!.textContent!, ` ${x.querySelector('b')!.textContent}`), color: x.querySelector('i')?.style.background })),
      ...[...r.values.children].map((v) => ({ text: v.textContent!, color: (v as HTMLElement).style.color })),
    ])
  }

  update(studies: Iterable<StudyState>, view: TimeView, area: Area, index: number | null) {
    this.element.style.top = `${area.top + 4}px`
    for (const s of studies) {
      const parts = this.rows.get(s.options.id)
      if (!parts) continue
      parts.title.textContent = s.options.title
      parts.row.classList.toggle('hidden', !s.visible)
      const note = s.content?.note
      parts.note.hidden = !note || !s.visible
      parts.note.title = note?.hint ?? ''
      parts.note.firstElementChild!.textContent = note?.text ?? ''
      parts.note.lastElementChild!.textContent = note?.badge ?? ''
      const remarks = s.visible ? (s.content?.remarks ?? []) : []
      const said = JSON.stringify(remarks)
      if (parts.said !== said) {
        parts.said = said
        parts.remarks.replaceChildren(...remarks.map((n) => {
          const word = document.createElement('span')
          if (n.color) word.append(Object.assign(document.createElement('i'), { style: `background: ${n.color}` }))
          if (n.opens !== undefined) {
            const b = document.createElement('button')
            b.type = 'button'
            b.className = 'chip'
            b.title = n.opens
            b.innerHTML = '<svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M4 6l4 4 4-4"/></svg>'
            b.prepend(n.text)
            b.onclick = () => s.options.onSettings?.()
            word.append(b)
          } else word.append(n.text)
          if (n.names) word.append(document.createElement('b'))
          return word
        }))
      }
      const missing = s.status.kind === 'missing' && s.visible ? s.status : null
      const bare = missing !== null && !s.content?.plots?.length
      parts.remarks.hidden = bare
      parts.empty.hidden = !bare
      if (missing && bare) {
        // Below the row of the title, in the middle of its area.
        parts.empty.style.width = `${view.width - 16}px`
        parts.empty.style.height = `${Math.max(0, area.height - 32)}px`
        const says = JSON.stringify([missing.message, missing.more])
        if (parts.empty.dataset.says !== says) {
          parts.empty.dataset.says = says
          const [title, more, remove] = [document.createElement('strong'), document.createElement('span'), document.createElement('button')]
          title.textContent = missing.message
          more.textContent = missing.more
          remove.type = 'button'
          remove.textContent = t.chart.removeArea
          remove.onclick = missing.onRemove
          parts.empty.replaceChildren(title, more, remove)
        }
      }
      parts.status.className = missing ? 'status absent badge' : `status ${s.status.kind}`
      parts.status.textContent = s.status.kind === 'error' ? s.status.message : missing ? missing.short : s.status.kind === 'computing' ? '…' : (s.options.note ?? '')
      parts.status.title = s.status.kind === 'error' ? s.status.message : missing ? `${missing.message} ${missing.more}` : ''
      if (parts.eye) {
        const label = s.visible ? t.chart.hide : t.chart.show
        parts.eye.title = label
        parts.eye.setAttribute('aria-label', label)
      }
      const digits = s.options.precision ?? (s.options.area === 'price' ? view.market.digits : digitsFor(area.max - area.min))
      const text = (value: number) => s.options.format?.(value, false) ?? format(value, digits)
      const all = s.visible ? legendValues(s, view, index).filter((v) => Number.isFinite(v.value)) : []
      remarks.forEach((n, i) => {
        if (!n.names) return
        const found = all.find((v) => v.title === n.text)
        parts.remarks.children[i]!.querySelector('b')!.textContent = found ? text(found.value) : ''
      })
      const values = all.filter((v) => !remarks.some((n) => n.names && n.text === v.title))
      // Nothing to say about it: no title, or only the name of what cannot be used here and has no value at this time.
      const { onVisible, onSettings, onRemove } = s.options
      parts.row.hidden = s.options.title === '' || (all.length === 0 && s.status.kind === 'ready' && !onVisible && !onSettings && !onRemove)
      while (parts.values.childElementCount > values.length) parts.values.lastElementChild!.remove()
      values.forEach((v, i) => {
        const span = (parts.values.children[i] as HTMLElement | undefined) ?? parts.values.appendChild(document.createElement('span'))
        span.textContent = text(v.value)
        span.style.color = v.color
      })
    }
  }
}

const icons = {
  eye: '<path d="M1.5 8s2.5-4.5 6.5-4.5S14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z"/><circle cx="8" cy="8" r="2"/>',
  settings: '<path d="M2 4.5h6M12 4.5h2M2 11.5h2M8 11.5h6"/><circle cx="10" cy="4.5" r="1.8"/><circle cx="6" cy="11.5" r="1.8"/>',
  gear: '<circle cx="8" cy="8" r="2"/><path d="M6.9 1.8h2.200l.35 1.700 1.100.6 1.650-.55 1.100 1.900-1.300 1.150v1.250l1.300 1.150-1.100 1.900-1.650-.55-1.100.6-.35 1.700H6.900l-.35-1.700-1.100-.6-1.650.55-1.100-1.900L4 7.850V6.600L2.700 5.450l1.100-1.900 1.650.55 1.100-.6z" transform="translate(0 .75)"/>',
  remove: '<path d="M4 4l8 8M12 4l-8 8"/>',
}
