import type { Limit, Status } from './model'

/** Finds the moment in which new orders get locked. The first state of an account is no news, otherwise each reload would tell it again. */
export class LockWatch {
  private last = new Map<string, Limit | null>()

  /** The limit that locked them just now. */
  next(accountId: string, { locked }: Pick<Status, 'locked'>): Limit | null {
    const before = this.last.get(accountId)
    this.last.set(accountId, locked)
    return before === null ? locked : null
  }
}
