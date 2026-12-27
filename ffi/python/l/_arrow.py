# The l.* Arrow extension types, one set for the process. A module of its own,
# imported by the first conversion that needs pyarrow: Python runs a module
# once, and a second thread waits until it has ended. So none sees only some
# of them.
import pyarrow as pa                                                            # ImportError if pyarrow is not installed (the arrow extra)
EXT = {}                                                                        # name: the l.* type, complete once this module is imported
class LType(pa.ExtensionType):                                                  # L's lanes with no exact Arrow form, told apart by name
    def __init__(self, name, storage):                                          # name without "l."; storage, the Arrow type of the lanes
        super().__init__(storage, "l." + name)                                  # registered under "l.<name>", e.g. l.month over int32
    def __arrow_ext_serialize__(self):                                          # what Arrow IPC and Parquet store for the type
        return self.extension_name[2:].encode()                                 # the bare name: b"month"
    @classmethod                                                                # Arrow calls it on the class when it reads the type back
    def __arrow_ext_deserialize__(cls, storage, data):                          # the inverse of __arrow_ext_serialize__
        return cls(data.decode(), storage)                                      # the same l.* type over the stored storage type
for name, storage in (("guid", pa.binary(16)), ("char", pa.uint8()),            # the seven l.* types and their storage
                      ("month", pa.int32()), ("minute", pa.int32()),            # the int32 temporals keep L's own counts
                      ("second", pa.int32()), ("time", pa.int32()),             # L's own counts: months from 2000; minutes, seconds, milliseconds
                      ("datetime", pa.float64())):                              # datetime: float days from 2000
    EXT[name] = LType(name, storage)                                            # one instance per name
    try:                                                                        # register, so pyarrow rebuilds the type wherever it reads it
        pa.register_extension_type(EXT[name])                                   # process-wide, in pyarrow
    except pa.ArrowKeyError: pass                                               # Reuse a registration left by an earlier import
