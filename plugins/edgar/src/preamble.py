# The first lines of every module on EDGAR's worker (`module!`, the preload), before edgartools does anything: one
# request each, so a 403 or 429 reaches the caller, which holds the wait. stamina's switch is the process's, and the
# worker runs whichever module a read asks for first.
import stamina

stamina.set_active(False)
