# Exchange contacts between field computers

Each computer writes to its own local SQLite logbook. A shared directory
carries encrypted snapshots, or the computers exchange
[over a private network](#share-over-a-private-network) through one that
coordinates. Contacts take part when sharing is on in the
window, or when they are entered with `field save`.
Never put a live database, its WAL or the activation key in that directory.

This is a workflow for a trusted team. New contacts, edits, deletions
and restores all travel. Everyone holding the key can read, add and change
contacts. The folder does not identify individual
devices, enforce a roster or revoke one operator. Use a different key for
each activation. Use a private directory with restrictive access for keys,
especially on Windows. Keep a protected backup and share the key separately
from the snapshots. The original ADIF and local database remain plaintext.

## Before leaving

Back up existing logs before opening them with this release. Put the same
release on every computer: an older one refuses the new snapshots. On one computer run
`fathomlogger field key park.key`. Copy that same key securely to each station.
Prepare an empty exchange directory on removable storage or a field LAN share.

## Share from the window

Open **Shared log** on every computer.

1. On the first computer choose **New key…** and save the key. Copy the file to
   the others and choose it there with **Choose…**.
2. Choose the same shared folder on each: a drive the computers share, or a
   memory stick that you carry between them.
3. Give each computer its own name. Set the UTC time from which contacts are
   shared. Earlier contacts stay private.
4. Turn on **Share this log**.

The window exchanges every 30 seconds, and right after a contact is logged or
changed. Each computer keeps one file in the folder, `NAME.ID.fqs`, and reads
the others. Logging never waits for the folder. When the folder cannot be
reached, contacts are saved here and exchanged later.

The **Shared log** button shows how many contacts are only on this computer.
A contact counts as copied once another computer has written a file that holds
it. A file that was only copied to the folder proves nothing about the others,
so a memory stick has to come back from the other computer first. The list
shows the computers that have used the folder and how far behind each was when
it last wrote. It cannot show a computer that never took part.

Turning sharing off stops the exchange. It does not remove anything from the
folder or from the other computers. ADIF files that you import on two computers
become two contacts when they fall in the shared time, so import on one.

## Share over a private network

There are two ways, and every computer of a log uses the same one.

| Way | Choose it when |
|---|---|
| Through a coordinator | One computer stays on the whole time. Only that one listens on the network and lets others in |
| Every computer with every other | Any of them may be off or leave. Every one listens, and any operator can let a computer in or take one out |

Through a coordinator, one computer coordinates. The others join it once with a code, and from then
on compare their logs with it every 5 seconds and right after a contact is
logged or changed. Every contact is saved on the computer that made it first.
The coordinator only passes copies on, so logging never waits for it and goes
on without it. No internet connection is used or needed.

It is off until you turn it on. While it is off, the logger listens nowhere on
the network.

### On the coordinator

1. Open **Shared log** and choose or make the activation key.
2. Choose **Network: this computer coordinates**, name the computer, and pick
   the address to listen at. Only one private address is opened, with port
   7330 unless you type another. Public addresses and "every network" are
   refused. A firewall on this computer must let that port in.
3. Turn on **Share this log**, then **Add a computer…**. It shows the address,
   a code and a fingerprint. The code works once, for 10 minutes, and ends
   after 5 wrong tries.
4. When the other computer asks to join, check its name and choose **Accept**.
   Nothing is exchanged before that.

### On each other computer

1. Open **Shared log**, choose **Network: join a coordinator** and name the
   computer.
2. Type the coordinator's address and choose **Find**. Nothing is sent yet.
3. Compare the fingerprint with the one on the coordinator's screen. If they
   differ, another computer is answering: stop there.
4. Type the code and choose **They match, join**.

The activation key comes over the encrypted connection, so no key file has to
be carried around. Later starts connect again by themselves, and only to the
same certificate.

### Every computer with every other

There is no coordinator here. Each computer listens at its own private address
and calls every other one.

1. On the first computer choose the activation key, then **Network: every
   computer with every other**. Name it, pick the address to listen at and turn
   on **Share this log**.
2. On that computer, or later on any other that takes part, choose **Add a
   computer…**.
3. On the new computer choose the same way, name it and pick its own address.
   Type the address of the one that shows the code, choose **Find**, compare the
   fingerprint, type the code and choose **They match, join**.
4. The operator who showed the code chooses **Accept**. That one yes counts for
   all: the others let the new computer in by themselves within seconds.

**Remove** works the same way. Any operator can take a computer out, and it is
out everywhere as soon as each of the others hears of it. One that is off hears
of it when it is back. The removed computer needs a new code to return.
**Leave this log** tells the others the same, if sharing is on at that moment.

If one computer gets another address, turn sharing off, pick the new address and
turn it on. It tells the others. If all of them moved, for example to another
network, none knows where the others are. Join again with a code: each is
recognized as the same computer.

Two computers that cannot reach each other still get each other's contacts
through a third. They then show each other as not heard from, and the logs are
not called the same.

### What it shows

| Shown | Means |
|---|---|
| 3 only here | No other computer has confirmed that it stored these contacts, since this program started |
| each on at least two computers | Another computer committed them, and said so afterwards |
| checked to be the same on all | Every computer that joined was heard from in the last 15 seconds and holds the same contacts, versions and deletions, and no conflict waits |
| 2 contacts behind | That computer did not have these when it last compared |

**Export the final log** in the Shared log dialog writes the shared contacts to
an ADIF file for the club to submit. It is refused until every computer that
joined is here and holds the same, and names the ones that are missing. Remove a
computer that is gone for good first, knowing that contacts made only there are
not in the file. `<name>.manifest.json` beside it lists each contact's ID and
version, the computers that were checked and the SHA-256 of the ADIF file, so
two people can compare what they have. FathomLogger submits nothing itself. A
shared folder cannot show whether a laptop still holds contacts, so the final
log needs sharing over the network.

The coordinator lists every computer that joined and when it was last heard
from, and the others see the same list. Without a coordinator, each computer
shows whom it heard from itself. A computer that is gone for good keeps
the logs from being called the same until you remove it. One that never joined
cannot be shown.

### Serial numbers in a contest

When the exchange you set up has `#` in it, the computers of a shared log do not send
the same number twice. Typing a call reserves the next number, for the log or for the
band as the contest's rules say. The coordinator hands the numbers out. Without a
coordinator, one of the computers that are on does it.

A reserved number stays with the computer until it logs a contact, so numbers can go out
in another order than the contacts were made. When nobody answers within 1.5 seconds, the
computer counts by itself and says so. Then, and when a network splits in two, a number can
repeat. The folder and removable drives cannot reserve numbers.

### Pass a spot to another operator

Open a spot's menu and choose **Pass to** and the computer whose station can
work it. The other operator sees the call, frequency, mode, park or summit and
comment above the spot list, and can draft it, tune to it or dismiss it. Their
radio, entry line and log stay as they are until then. The contact they log
keeps the summit or park, and comes back to you like any other.

Only computers heard from in the last 15 seconds are offered. A spot arrives
within a few seconds, is shown for ten minutes and is not kept on disk. You are
not told whether the other operator worked it. It needs sharing over the
network, not a shared folder.

### How it stays right

The two sides compare a digest of every contact with all its versions. Where
they differ they send those contacts whole, history included. There is no queue
to lose: after a crash, a lost answer or a restored backup, the next comparison
finds what is missing and repairs it. A contact that arrives twice is stored
once. A deletion is a version like any other, and a missing contact is never
taken as a deletion. Competing changes wait for a choice, as with the folder.
A contact that one side refuses is named and does not hold up the others.

### Who can do what

- A computer that joined can read, add and change contacts of this activation,
  as with the folder, and pass a spot to an operator. It cannot reach a radio, a file or a setting: the
  coordinator has no request for any of these.
- **Remove** ends a computer's connection at once. It keeps the contacts and the
  activation key it has. If it must not read a shared folder either, make a new
  key.
- Without a coordinator, any operator can also let computers in, and take them
  out, for everyone. A computer that you take out may have let in others before:
  look through the list afterwards. Each computer signs its own entry in the
  list, so none can change another's, and each two of them have a key of their
  own.
- Each activation key has its own list of computers. A coordinator started with
  another key knows none of them.
- The connection uses TLS 1.3 with a certificate that each listening computer makes itself.
  Computers and certificate are kept beside the log in `LOG.live`, readable
  only by you. Join codes are not saved.
- When a computer that listens loses its address, sharing closes and stays closed until
  you turn it off and on: the same address on another network may belong to
  strangers. The others keep logging and connect again afterwards.

Put the same release on every computer. Tried so far with several logs on one
computer, not yet with two laptops on a real network.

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
command line. With sharing off in the window, run `field sync`. The other computers take the change on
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
When sharing is on, the choice goes out with the next exchange. Otherwise run
`field sync` from the command line.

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
