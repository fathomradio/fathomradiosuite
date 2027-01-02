# Security

## Report a problem

Write to security@fathomradio.com. Please do not open a public issue for a problem that puts operators at risk.

Helpful details are the app and its version or commit, the operating system, what an attacker could do, and the steps to see it. Leave out passwords, keys and other people's data. You are told when the problem is confirmed and when a fix is in, and credited if you want to be.

## What matters most

- Anything that keys a transmitter without the operator, keeps it keyed, or gets around the transmit lease, the watchdog or the emergency stop.
- Access to the station or a log from another computer without the operator's approval: pairing, permissions, revoked devices, the [gateway](docs/gateway-design.md) and shared logs.
- Saved passwords, the signatures of updates, and files or radio messages that make a program run code or write where it should not.

## Supported versions

The suite is at version 0.1 and has no published release. Fixes go to `main`.

## By design

Programs listen on this computer only, unless the operator turns on access from a private network. Any program that runs under the same user on that computer can talk to the station program, as it can to other local services.
