"""A feed handler: L watches a socket and a Python callback frames it.

A producer thread writes N 16-byte records (an int64 id, a float64 price)
in ragged chunks. L watches the reading end (l.WATCH); each time it is
readable, on_feed reads what is there, frames whole records and calls the
L function upd once per record through the fire's host connection. The
main thread runs L's loop with recv() until the feed ends, then checks
the L table. Run with the l-native wheel installed: python3 feed.py [N].
"""
import os                                                                       # read the watched descriptor
import random                                                                   # vary the write boundaries
import socket                                                                   # connect the producer to L
import struct                                                                   # frame binary trades
import sys                                                                      # take the record count from argv
import threading                                                                # run the writer independently
import l                                                                        # embedded SDK and watch callbacks
N = int(sys.argv[1]) if len(sys.argv) > 1 else 10000                            # default to ten thousand trades
REC = struct.Struct("<qd")                                                      # little endian signed id and double price
def produce(sock, n):                                                           # send deliberately uneven chunks
    data = b"".join(REC.pack(i, i * 0.5) for i in range(n))                     # encode a half unit price step
    rng = random.Random(7)                                                      # make the split positions reproducible
    with sock:                                                                  # close the sending end at EOF
        while data:                                                             # drain the encoded tape
            cut = rng.randint(1, 3 * REC.size)                                  # split records across writes
            sock.sendall(data[:cut])                                            # send the whole selected prefix
            data = data[cut:]                                                   # keep the unsent suffix
def main():                                                                     # drive L until the producer closes
    a, b = socket.socketpair()                                                  # one socket per end of the feed
    threading.Thread(target=produce, args=(a, N), daemon=True).start()          # give the sending end to the writer
    buf, done = bytearray(), []                                                 # retain partial records and the EOF flag
    def on_feed(ctx, host, fd):                                                 # called on the interpreter thread
        chunk = os.read(fd, 65536)                                              # read up to 64 KiB per firing
        if not chunk:                                                           # a zero length read marks EOF
            done.append(True)                                                   # tell the outer loop to exit
            return l.CLOSED                                                     # ask L to close the watch
        buf.extend(chunk)                                                       # append after any previous tail
        whole = len(buf) - len(buf) % REC.size                                  # stop at the last full trade
        for i, px in REC.iter_unpack(buf[:whole]):                              # decode only complete records
            host.call("upd", ctx.list([ctx.atom(l.I64, i),                      # build a row with a signed id
                                       ctx.atom(l.F64, px)]))                   # pass the double price to L with it
        del buf[:whole]                                                         # carry any remaining bytes to the next firing
        # None keeps the watch; the fire's values die when it returns.
    with l.start(l.EMBED) as ctx, ctx.open(l.HOST) as q:                        # own the interpreter for this scope
        q.eval("t:([]id:`long$();px:`float$()); upd:{`t insert x}")             # define the destination and row handler
        w = ctx.open(l.WATCH, fd=b.detach(), watch=on_feed)                     # give the receiving descriptor to L
        while not done:                                                         # drive callbacks until EOF
            w.recv(1000)                                                        # wait at most one second per pass
        rows = ctx.unbox(q.eval("count t"), l.I64)                              # count accepted trades
        last = ctx.unbox(q.eval("last t`px"), l.F64)                            # read the final price
        assert (rows, last) == (N, (N - 1) * 0.5), (rows, last)                 # check both delivery count and order at the tail
        print(f"feed: {rows} rows")                                             # report the observed count
if __name__ == "__main__":                                                      # keep imports free of feed traffic
    main()                                                                      # run the example
