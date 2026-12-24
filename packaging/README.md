# Fathom station

The programs in this package:

- `fathom-stationd` is the one owner of your radio. The other Fathom apps ask it for the dial, and for the transmitter.
- `fathom-voice` plays your recorded messages.
- `fathom-netaudio` carries receive audio over a private network.

Installing starts nothing, opens no port and allows no transmitting. Each program lists its options with `--help`.

## Start it

    fathom-stationd --panel --rigctld 127.0.0.1:4532

Then open http://127.0.0.1:7310/ in a browser on the same computer. Add `--arm-tx` only when apps may transmit, and try that into a dummy load first.

To keep the station running for your user while you are logged in:

    systemctl --user enable --now fathom-station

`systemctl --user edit fathom-station` is where its command line goes; `/usr/lib/systemd/user/fathom-station.service` has an example. On a computer without a screen, `loginctl enable-linger` keeps it running when nobody is logged in.

Your user needs the group `dialout` for a serial port, and `audio` for a sound card:

    sudo usermod -aG dialout,audio $USER

## Newer and older versions

Check a download first, in the folder that also holds `SHA256SUMS`:

    sha256sum --ignore-missing -c SHA256SUMS

Then install it over the one you have. A station that runs keeps the old version until you restart it, so an update never stops a transmission:

    sudo apt install ./fathom-station_VERSION_ARCH.deb
    systemctl --user restart fathom-station

Keep the last file that worked. To go back:

    sudo apt install --allow-downgrades ./fathom-station_OLDER_ARCH.deb

Saved setups, paired devices and radio names stay in your own folder. Installing and removing leave them alone.

## Without installing

The `.tar.gz` holds the same programs. Unpack it anywhere and run `bin/fathom-stationd`. Keep each version in its own folder to go back to it.
