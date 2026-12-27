-- test.lua: presses the keys of the page's configuration, for test.py.         -- it lies in setup.lua
vim.cmd('filetype on')                                                          -- as with a user's own init.lua
dofile('setup.lua')                                                             -- the configuration, with L's port
local dap, stops = require('dap'), 0                                            -- the plugin, and how often it stopped
dap.listeners.after.event_stopped.test = function(session, body)                -- each stop
  session:request('stackTrace', { threadId = 1 }, function(_, found)            -- where
    local top = found.stackFrames[1]                                            -- the innermost call
    local ask = { expression = 'fee s', frameId = top.id }                      -- as in the REPL
    session:request('evaluate', ask, function(_, value)                         -- what it says
      print(body.reason, top.name, top.line, value.result)                      -- for test.py
      stops = stops + 1                                                         -- this one is done
      if stops == 1 then dap.step_over() else dap.disconnect() end              -- go on
    end)                                                                        -- of the value
  end)                                                                          -- of the calls
end                                                                             -- of the stop
vim.cmd('edit fills.q')                                                         -- the example
vim.api.nvim_win_set_cursor(0, { 5, 0 })                                        -- line 5
vim.fn.maparg('<F9>', 'n', false, true).callback()                              -- a breakpoint
vim.fn.maparg('<F5>', 'n', false, true).callback()                              -- attach
vim.wait(20000, function()                                                      -- until both stops are done
  return stops > 1 and not dap.session()                                        -- and the session is closed
end)                                                                            -- or the time is over
