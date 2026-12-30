import { useRef, useState, type FormEvent } from 'react'
import { useAway } from './away'
import { cellsOf, type DeskStore, type Grid, grids, mostWindows, useDesk, windowsOf } from './desk'
import { Icon } from './icons'
import { t } from './strings'

/** A small picture of a grid. */
export function GridIcon({ grid }: { grid: Grid }) {
  return (
    <span className="grid-icon" style={{ gridTemplateAreas: areasOf(grid) }} aria-hidden="true">
      {cellsOf(grid).map((c) => <i key={c} style={{ gridArea: c }} />)}
    </span>
  )
}

/** Keys that are numbers would come first. */
export const order: Grid[] = ['1', '2h', '2v', '3', '4', '6', '8']

export const areasOf = (grid: Grid) => grids[grid].map((row) => `"${row}"`).join(' ')

export function LayoutMenu({ store }: { store: DeskStore }) {
  const { scene, layouts, unsaved } = useDesk(store)
  const [open, setOpen] = useState(false)
  const box = useAway(open, () => setOpen(false))
  const name = useRef<HTMLInputElement>(null)

  function save(e: FormEvent) {
    e.preventDefault()
    const value = name.current!.value.trim()
    if (!value) return
    store.keep(value)
    name.current!.value = ''
  }

  return (
    <div className="drop layout-menu" ref={box}>
      <button type="button" aria-expanded={open} title={t.layout.title} aria-label={t.layout.title} onClick={() => setOpen(!open)}><Icon name="layout-grid" /><span className="label">{t.layout.title}</span></button>
      {unsaved && <em className="tag" title={t.layout.unsavedHint}>{t.layout.unsaved}</em>}
      {open && (
        <div className="menu">
          <h1>{t.layout.title}</h1>
          <div className="grids">
            {order.map((grid) => (
              <button type="button" key={grid} title={t.layout.charts(cellsOf(grid).length)} aria-label={t.layout.grids[grid]} aria-pressed={scene.grid === grid} onClick={() => store.setGrid(grid)}>
                <GridIcon grid={grid} />
              </button>
            ))}
          </div>
          <button type="button" className="add-window" disabled={windowsOf(scene).length >= mostWindows} title={t.layout.windowHint} onClick={() => { store.addWindow(); setOpen(false) }}><Icon name="plus" size={16} />{t.layout.window}</button>
          <h2>{t.layout.links}</h2>
          {(['symbol', 'timeframe', 'crosshair'] as const).map((key) => (
            <label key={key}>
              <input type="checkbox" checked={scene.links[key]} onChange={(e) => store.link({ [key]: e.target.checked })} />
              {t.layout.link[key]}
            </label>
          ))}
          {layouts.length > 0 && <h2>{t.layout.saved}</h2>}
          {layouts.map((l) => (
            <div className="saved" key={l.id}>
              <button type="button" onClick={() => { store.open(l.id); setOpen(false) }}><GridIcon grid={l.scene.grid} />{l.name}</button>
              <button type="button" className="icon" title={t.layout.remove(l.name)} aria-label={t.layout.remove(l.name)} onClick={() => store.forget(l.id)}><Icon name="x" size={14} /></button>
            </div>
          ))}
          <form onSubmit={save}>
            <input ref={name} placeholder={t.layout.name} aria-label={t.layout.name} maxLength={60} />
            <button className="primary">{t.layout.save}</button>
          </form>
        </div>
      )}
    </div>
  )
}
