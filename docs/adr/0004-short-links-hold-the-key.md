# A short link holds the key, the site holds an encrypted record

A Tailcat address is about 200 characters. The link instead carries a random ten-character code, and
the site stores the address encrypted with a key derived from that code. The code sits after the `#`,
so the site never receives it and cannot open a share. The derivation is deliberately slow, which
makes guessing codes against a leaked store expensive.

Rejected: a plain shortener (`?link=`), because the server and its logs could then open every share,
and deriving the host's own keys from a short seed, because every recipient could then pose as the
sender. When the store does not answer, hosts fall back to the long link. Records expire after two
days unless their host renews them.
