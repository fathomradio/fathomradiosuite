# Exchange contacts between field computers

Each computer writes to its own local SQLite logbook. Only contacts entered
with `field save` participate. A shared directory carries encrypted snapshots.
Never put a live database, its WAL or the activation key in that directory.

This is a manual workflow for a trusted team. New contacts, edits, deletions
and restores all travel. Everyone holding the key can read, add and change
contacts. It does not identify individual
devices, enforce a roster or revoke one operator. Use a different key for
each activation. Use a private directory with restrictive access for keys,
especially on Windows. Keep a protected backup and share the key separately
from the snapshots. The original ADIF and local database remain plaintext.

## Before leaving

Back up existing logs before opening them with this release. Put the same
release on every computer: an older one refuses the new snapshots. On one computer run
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
ID fails. A retry still finds the contact after it was edited. Two operators independently recording the same exchange with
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
   Verification compares every contact and its whole history, in both
   directions. It fails while a conflict is waiting for a choice.
   It covers that snapshot only. Account for every participating computer
   separately before leaving the park. Save a second copy on separate media.

To repair a restored or incomplete log, run
`fathomlogger field import local.sqlite park.key final.fqs` and verify again.
If the restored log has additional contacts, sync those back to the team
and export a new final snapshot. An old snapshot cannot delete newer rows.

## Edits, deletions and conflicts

Edit, delete or restore a shared contact as usual, in the window or from the
command line, then run `field sync`. The other computers take the change on
their next pass. An older snapshot that turns up later cannot undo it.

If two computers changed the same contact without seeing each other's change,
both versions are kept. Each computer goes on showing its own, the rest of
the log keeps syncing, and `field sync` reports the conflict. The same change
made on both is not a conflict. List and settle them on any one computer:

```text
fathomlogger field conflicts local.sqlite park.key
fathomlogger field resolve local.sqlite park.key CONTACT VERSION
fathomlogger field sync local.sqlite park.key EXCHANGE
```

In the window, open **Shared log**, choose the activation key file and pick
the version to keep. The window remembers where the key file is, not the key.
Run `field sync` afterwards from the command line.

`conflicts` shows each side by UTC, call and originating station, with only
the fields that differ. CONTACT and VERSION may be shortened to 8 digits or
more. To combine two versions, resolve to one and then edit it. The version
not chosen stays in the contact's history. Clocks never decide. If two
computers settle the same conflict differently, it comes back as a conflict.

## Failure handling

Each snapshot is authenticated with XChaCha20-Poly1305 and a fresh random
nonce. A file is capped at 32 MiB. Format 2 carries each contact's history.
Snapshots in format 1, which held contacts as first saved, can still be
imported. Sync publishes a completed file by renaming a temporary file
in the same directory. Interrupted .partial files are ignored. A damaged,
or wrong-key snapshot stops the pass and changes nothing. Earlier completed imports
remain durable. Keep both copies, isolate the suspect file and obtain a
fresh export from its source. Never resolve a conflict by silently changing
the event ID. A failed publish can be retried after connectivity returns.

No remote upload jobs are created. A matching snapshot in the exchange
folder does not prove that every device imported it. Retain source logs and
backups.
