// SPDX-License-Identifier: GPL-2.0-or-later
import { type App, type InternetUse, internetUse } from "./internet.ts"

/** What this app asks on the internet, whom, and what they learn. */
export function InternetList({ app, more = [] }: { app: App; more?: readonly InternetUse[] }) {
  const uses = [...internetUse(app), ...more]
  if (!uses.length) return <p className="text-sm">{app} does not use the internet.</p>
  return (
    <div className="overflow-x-auto text-sm">
      <p className="mb-2">Each of these is off until you turn it on. Nothing else in {app} uses the internet.</p>
      <table className="w-full text-left">
        <thead className="text-muted">
          <tr>
            {["Feature", "Contacts", "Sends"].map((name) => (
              <th key={name} scope="col" className="py-1 pr-4 font-medium">{name}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {uses.map((use) => (
            <tr key={use.feature} className="border-t border-line align-top">
              <th scope="row" className="py-1 pr-4 font-normal">{use.feature}</th>
              <td className="py-1 pr-4">{use.asks}</td>
              <td className="py-1">{use.tells}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
