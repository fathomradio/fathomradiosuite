# Alert script

FathomLogger can start a program of yours when a spot alerts. It is off until
you choose a file in **Alerts…** and turn it on. Alt+S switches it off and on.

- The program starts with no arguments and gets one JSON document on its
  standard input. Read it to the end.
- Nothing that was received becomes a command, an argument or a file name.
  Treat what is in the JSON the same way: a comment or a call is text that
  someone else sent.
- It has 10 seconds. One that takes longer is stopped.
- One runs at a time. If more alerts come meanwhile, the newest list follows.
- An exit status other than 0 counts as a failure. The first line it wrote to
  standard error is shown in Alerts.

On macOS and Linux the file must be executable. On Windows use an `.exe`,
`.bat` or `.cmd`. A `.ps1` file does not start by itself: call it from a `.cmd`.

## The document

```json
{
  "format": "fathomlogger-roster",
  "version": 1,
  "at": "2026-12-23T02:00:00.000Z",
  "test": false,
  "alerted": ["K1ABC"],
  "stations": {
    "K1ABC": [
      {
        "freqHz": 14025000,
        "band": "20M",
        "mode": "CW",
        "heardAt": "2026-12-23T01:59:40.000Z",
        "sources": ["cluster"],
        "spotter": "N0CALL",
        "comment": "CQ POTA US-9998",
        "grid": null,
        "entity": "United States",
        "continent": "NA",
        "cqZone": 5,
        "ituZone": 8,
        "prefix": "K1",
        "references": [{ "program": "POTA", "reference": "US-9998", "status": "new" }],
        "wanted": true,
        "needs": ["new park"],
        "watches": [],
        "workedHere": false,
        "inLog": false,
        "alert": { "kind": "ever", "why": "new park" }
      }
    ]
  }
}
```

`stations` has every station your spot rules show, by call, once for each
frequency. `alert` is null for the ones that did not alert now. `needs` says
what a contact would add, and `watches` names the watches that matched. `test`
is true when you pressed **Test**. Fields may be added within version 1.
