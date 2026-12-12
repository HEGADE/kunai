package telegram

import (
	"encoding/json"
	"sync"

	"github.com/hegade/kunai/internal/chart"
	"github.com/hegade/kunai/internal/session"
)

// A chart the agent drew, for a chat that cannot draw one: its title and a
// table of its values (chart.Markdown), written into the reply where the
// picture sits in the app.
//
// This is sent under the strict policy too, and that is consistent with it
// rather than an exception. The policy keeps INCIDENTAL spill off Telegram, a
// file the agent read or the output of a command; a chart is neither. It is
// part of the answer, numbers the model chose to show the reader, exactly as
// the prose around it is, and the prose is what this channel exists to carry.

// chartRows is how much of a chart a chat gets before the rest is left to the
// app: enough to read, short of a wall.
const chartRows = 15

// chartCalls remembers a render_chart call's input until its answer arrives,
// because only the answer says whether the server drew it or refused it, and
// only the call carries the data. Bounded: a call whose answer never comes
// (the session died mid-turn) must not be kept for ever.
type chartCalls struct {
	mu sync.Mutex
	in map[string]json.RawMessage
}

const maxPendingCharts = 32

func (c *chartCalls) note(ev session.AppEvent) {
	for _, blk := range ev.Blocks {
		if blk.Type != "tool_use" || !chart.IsTool(blk.Name) || blk.ID == "" {
			continue
		}
		c.mu.Lock()
		if c.in == nil || len(c.in) >= maxPendingCharts {
			c.in = map[string]json.RawMessage{}
		}
		c.in[blk.ID] = blk.Input
		c.mu.Unlock()
	}
}

// answer returns the table for a chart that was drawn. A refused chart says
// nothing: the model is about to try again, and the failure is its business.
func (c *chartCalls) answer(ev session.AppEvent) (string, bool) {
	c.mu.Lock()
	in, ok := c.in[ev.ToolUseID]
	delete(c.in, ev.ToolUseID)
	c.mu.Unlock()
	if !ok {
		return "", false
	}
	if ev.IsError {
		return "", true // swallowed, not rendered as a failed tool
	}
	s, err := chart.Validate(in)
	if err != nil {
		return "", true
	}
	return chart.Markdown(s, chartRows), true
}
