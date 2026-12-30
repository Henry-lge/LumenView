// A reporter that only writes down which tests have a result.
export default async function* names(events) {
  for await (const { type, data } of events) {
    if (type === 'test:pass' || type === 'test:fail') yield `${JSON.stringify(data.name)}\n`
  }
}
