/** Certainly nothing was changed. After any other error nobody knows. The code is one of `ErrorCode` in crates/api. */
export class Refused extends Error {
  constructor(readonly code: 'invalidArgument' | 'notFound' | 'limitExceeded' | 'notSent' | 'internal', message: string) {
    super(message)
  }
}
