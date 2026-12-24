// Pictures and charts that are kept for the next time, in the browser's database.

function open(name: string): Promise<IDBDatabase> {
  return new Promise((done, fail) => {
    const ask = indexedDB.open(name, 1)
    ask.onupgradeneeded = () => ask.result.createObjectStore("shots", { keyPath: "key" })
    ask.onsuccess = () => done(ask.result)
    ask.onerror = () => fail(ask.error ?? Error("no database"))
  })
}

/** What was kept, by key, or nothing when this browser keeps nothing. */
export async function readAll<T extends { key: number }>(name: string): Promise<T[]> {
  try {
    const db = await open(name)
    const all = await new Promise<T[]>((done, fail) => {
      const ask = db.transaction("shots").objectStore("shots").getAll()
      ask.onsuccess = () => done(ask.result as T[])
      ask.onerror = () => fail(ask.error ?? Error("not read"))
    })
    db.close()
    return all.filter((s) => s && Number.isFinite(s.key))
  } catch {
    return []
  }
}

/** Keep exactly these. Without a database they stay for as long as the window is open. */
export async function saveAll<T extends { key: number }>(name: string, all: T[]): Promise<void> {
  try {
    const db = await open(name)
    const write = db.transaction("shots", "readwrite")
    const store = write.objectStore("shots")
    store.clear()
    for (const one of all) store.put(one)
    await new Promise((done) => {
      write.oncomplete = write.onabort = write.onerror = done
    })
    db.close()
  } catch {
    // Nothing to be done about it.
  }
}
