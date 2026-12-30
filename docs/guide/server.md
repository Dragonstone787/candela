# Candela on a server

Candela also runs on a Linux machine without a screen, and you then open it in the browser of another computer.

## Set it up

[Install Candela](install-linux.md) over SSH and let it [start by
itself](install-linux.md#start-candela-when-you-sign-in). Then turn on
[Tailscale](other-computers.md#from-anywhere-with-tailscale) and ask for the pairing code:

```sh
T=$(candela token)
curl -X PATCH http://127.0.0.1:7733/api/settings -H "Authorization: Bearer $T" \
  -H "Content-Type: application/json" -d '{"tailscale": true}'
curl http://127.0.0.1:7733/api/pairing -H "Authorization: Bearer $T"
```

The answer has the code and the address, something like `100.101.102.103:7733`. Open the address in the browser of your
own computer and type the code.

Without Tailscale, send `{"bind": "0.0.0.0:7733"}` instead, restart Candela and use the server's normal address. If the
server has a firewall, open port 7733 in it.

## Change settings and fans

A paired computer can change the lights but not the settings or the fans. To change those, connect through SSH like
this:

```sh
ssh -L 7744:127.0.0.1:7733 you@server
```

Then type this on the server:

```sh
curl -X POST http://127.0.0.1:7733/api/local/ticket -H "Authorization: Bearer $(candela token)"
```

The answer has a `link`. Put `http://127.0.0.1:7744` in front of it and open the whole address on your computer within
ten seconds. Candela then treats your browser like one on the server itself.

## Several machines

Each machine has its own address and its own code. There is no page that shows them all together
yet, so make a bookmark for each.
