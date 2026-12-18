# Exchange contacts between field computers

Each computer writes to its own local SQLite logbook. Only contacts entered
with `field save` participate. A shared directory carries encrypted snapshots.
Never put a live database, its WAL or the activation key in that directory.

This is a manual, create-only workflow for a trusted team. Everyone holding
the key can read and contribute contacts. It does not identify individual
devices, enforce a roster or revoke one operator. Use a different key for
each activation. Use a private directory with restrictive access for keys,
especially on Windows. Keep a protected backup and share the key separately
from the snapshots. The original ADIF and local database remain plaintext.

## Before leaving

Back up existing logs before opening them with schema 3. On one computer run
`fathomlogger field key park.key`. Copy that same key securely to each station.
Prepare an empty exchange directory on removable storage or a field LAN share.

## Save while offline

Run `fathomlogger field id` once per contact. Keep the printed number with
the single-record ADIF input until the save is confirmed. Substitute that
number for EVENT_ID.

```text
fathomlogger field save local.sqlite park.key EVENT_ID contact.adi
```

If the result was lost, retry with the same ID and unchanged record. The
command returns the original local row. A different payload under the same
ID fails. Two operators independently recording the same exchange with
different IDs keep both observations for review. There is no automatic
callsign or time-based deletion.

## Reconcile and check

1. On A, run `fathomlogger field sync local.sqlite park.key EXCHANGE`.
2. On B, run the same command with B's own local database. Repeat on A.
   Run another pass on each computer after all stations have published.
   Each invocation scans once. It does not run in the background.
3. Pause entry. On the lead computer run
   `fathomlogger field export local.sqlite park.key final.fqs`.
   Choose a fresh filename. Copy the snapshot to the other computers.
4. On each computer run
   `fathomlogger field verify local.sqlite park.key final.fqs`.
   Verification compares every event ID and its stored contact content.
   It covers that snapshot only. Account for every participating computer
   separately before leaving the park. Save a second copy on separate media.

To repair a restored or incomplete log, run
`fathomlogger field import local.sqlite park.key final.fqs` and verify again.
If the restored log has additional contacts, sync those back to the team
and export a new final snapshot. An old snapshot cannot delete newer rows.

## Failure handling

Each snapshot is authenticated with XChaCha20-Poly1305 and a fresh random
nonce. The version 1 format accepts initial revisions only and caps a file
at 32 MiB. Sync publishes a completed file by renaming a temporary file
in the same directory. Interrupted .partial files are ignored. A damaged,
wrong-key or conflicting snapshot stops the pass. Earlier completed imports
remain durable. Keep both copies, isolate the suspect file and obtain a
fresh export from its source. Never resolve a conflict by silently changing
the event ID. A failed publish can be retried after connectivity returns.

No remote upload jobs are created. A matching snapshot in the exchange
folder does not prove that every device imported it. Changes and deletions
need a later revision protocol. Retain source logs and backups.
