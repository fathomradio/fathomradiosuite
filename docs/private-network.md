# See your station from elsewhere

You can watch your station's frequency from a phone or laptop that is away from home. You bring your own private network tool. Fathom has no relay, account or subscription, and you open no port on your router.

Two examples are below. Any tool, or a routed network of your own, works when it gives the station computer a [private address](gateway-design.md#shape) of its own. At a field event the local network is enough, with no internet at all: follow [Devices on your network](station-api.md#devices-on-your-network).

**Not tried yet on real networks.** This guide follows what the makers of both tools publish and the rules of the gateway. Checking it with two providers is part of [#5](https://github.com/fathomradio/fathomradiosuite/issues/5).

## 1. Join both devices to the private network

### Tailscale

1. Install it on the station computer and on the phone or laptop, and sign in on both.
2. On the station computer, run `tailscale ip -4`. It prints an address that starts with `100.`.
3. In the access rules, let only your own devices reach TCP port 7320 on the station computer.

### NetBird

1. Install it on both and connect them. You can use the hosted service or run your own.
2. In the dashboard, read the address of the station computer.
3. Add a policy from the group of your own devices to the station computer, for TCP port 7320 and in that direction only. Then remove the **Default** policy, which lets every device reach every other one. Do this last, and only if nothing else relies on it.

## 2. Start the gateway on that address

```sh
fathom-stationd --gateway 100.64.0.10:7320
```

Use your own address. Type addresses, not names: the gateway answers only to the address it was given, so the names that these tools offer are refused.

Start the private network tool first. If its address goes away later, the gateway closes and stays closed until you turn it on in the controls. The station carries on.

## 3. Let the device in

[Show a code](station-api.md#devices-on-your-network) on the station computer, open `https://100.64.0.10:7320` on the device, and compare the fingerprint before you accept the certificate. Do this once at home, where you can see both screens. The device can view. **May tune** is a separate choice.

## What it can do

| | From elsewhere |
| --- | --- |
| Frequency, mode, split and whether the radio transmits | Yes |
| Tune | Only a device you allowed, with tuning turned on |
| Key the radio | Never |
| Hear the receiver and see its waterfall | Only a device you allowed, and only when you started the gateway with it. See below |

## Listen from elsewhere

This needs a receiver that offers a [receive stream](receive-streams.md) on the station computer, such as FathomSDR.

1. Start the receiver, for example `fathomsdr serve live:sound 7030000:500:cw --center 7050000 --rate-in 96000`. Its address is `127.0.0.1:7312`.
2. Start the station with `--gateway-receive 127.0.0.1:7312` beside `--gateway`.
3. Tick **May listen** for the device in the controls.
4. On the device, press **Listen** or **Waterfall**.

Listening uses about 130 kbit/s for each device, on the upload side of your home connection. The waterfall uses about 50. Up to 4 devices can listen at once. Sound arrives about a second late. Phones often stop it when the screen locks.

## When something is wrong

- **A device is lost.** Remove it in the controls at `127.0.0.1:7321`, and in the private network tool too. Either one is enough to keep it out.
- **You are at the radio.** Turn tuning off for a device, or turn the gateway off, in the same controls. Neither stops the station.
- **The link drops.** Tuning ends after 5 seconds of silence and has to be turned on again.

Never forward port 7320 on your router, and never pass on the station's own ports, 7310 to 7312. They have no password because they are meant for this computer only.
