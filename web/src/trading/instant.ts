import { practiceId } from '../api'
import { Cell } from '../live'

/** The accounts of this window get new names all the time, and there is only play money on them. So they share one choice. */
const nameOf = (accountId: string) => (accountId.startsWith(practiceId) ? practiceId : accountId)

/** Whether moved lines are sent at once on the account that is chosen now. Every account has its own choice, and in doubt it asks. */
export class Instant extends Cell<boolean> {
  private loaded = false
  private free = new Set<string>()
  /** What the user chose since the start. */
  private chosen = new Set<string>()
  private saving: Promise<void> = Promise.resolve()

  /** `failed` hears that it is off now but may be on after a restart. */
  constructor(
    private account: Cell<{ accountId: string } | null>,
    private save: (accountId: string, value: boolean) => Promise<void>,
    private failed: () => void,
  ) {
    super(false)
    account.subscribe(() => this.renew())
  }

  /** Certainly for the account of this moment, also before everybody has heard that it is another one. */
  now(): boolean {
    const account = this.account.value
    return account !== null && this.free.has(nameOf(account.accountId))
  }

  private renew() {
    if (this.value !== this.now()) this.set(this.now())
  }

  private turn(name: string, on: boolean) {
    if (on) this.free.add(name)
    else this.free.delete(name)
    this.renew()
  }

  /** The accounts that do not ask. Only the first time counts: later ones may be older than what the user chose meanwhile. */
  load(accounts: string[]) {
    if (this.loaded) return
    this.loaded = true
    for (const name of accounts) if (!this.chosen.has(name)) this.free.add(name)
    this.renew()
  }

  /** For the account that is chosen now. One after the other, so that the last choice is the one that is kept. */
  choose(value: boolean): Promise<void> {
    const account = this.account.value
    if (!account) return this.saving
    const name = nameOf(account.accountId)
    this.chosen.add(name)
    this.turn(name, value)
    this.saving = this.saving.then(() => this.save(name, value)).catch(() => {
      if (value) this.turn(name, false)
      else this.failed()
    })
    return this.saving
  }
}
