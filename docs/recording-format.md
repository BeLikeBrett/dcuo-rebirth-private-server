# Recording format

A `.dcuorec.gz` file is gzip. Unpacked, it starts with one text line:

```
dcuo-recording 1 build=a5a14396497b recorder=0.1.0
```

`build` is the first 12 characters of the SHA-256 of the player's `DCGAME.EXE`, so recordings from different game versions can be told apart.

After that line come the messages, in time order, all numbers big-endian:

| Size | Field |
| --- | --- |
| 4 bytes | Milliseconds since the first message |
| 1 byte | Connection number |
| 1 byte | 1 if the client sent it, 0 if the server sent it |
| 4 bytes | Length of the message |
| that many | The decrypted message; its first 4 bytes are the message type |

The real date, network addresses and account are not in the file.
