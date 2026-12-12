package power

import (
	"fmt"
	"time"
)

// The words. Every channel says exactly the same thing: a title, and a body.
// Telegram sends them as two lines, a phone shows them as a notification, the
// desktop app as a banner. They name the machine and the battery and nothing
// about any session beyond a count, which is what keeps a power alert inside
// the rule every push follows.

// nbsp joins a number to its unit, so "1 h 45 min" never breaks across lines.
const nbsp = " "

// Duration renders minutes as the design writes them: "33 min", "1 h 45 min",
// "2 h". Non-breaking spaces throughout.
func Duration(min int) string {
	h, m := min/60, min%60
	switch {
	case h == 0:
		return fmt.Sprintf("%d"+nbsp+"min", m)
	case m == 0:
		return fmt.Sprintf("%d"+nbsp+"h", h)
	default:
		return fmt.Sprintf("%d"+nbsp+"h"+nbsp+"%d"+nbsp+"min", h, m)
	}
}

func sessions(n int) string {
	if n == 1 {
		return "1 session"
	}
	return fmt.Sprintf("%d sessions", n)
}

// StopLabel is the Telegram button on a low or critical alert.
func StopLabel(n int) string { return "Stop " + sessions(n) }

// Clock renders a time as the reader's clock would, 24-hour, in loc.
func Clock(t time.Time, loc *time.Location) string {
	if loc == nil {
		loc = time.Local
	}
	return t.In(loc).Format("15:04")
}

// Text renders an event for machine name. loc is the zone times are written in.
func Text(name string, e Event, loc *time.Location) (title, body string) {
	switch e.Kind {
	case KindUnplugged:
		title = name + " is on battery"
		body = fmt.Sprintf("Unplugged from power with %d%% left", e.Level)
		if e.Minutes > 0 {
			body += ", about " + Duration(e.Minutes)
		}
		body += "."
	case KindReplugged:
		title = name + " is back on power"
		body = onPower(e, "Charging from")
	case KindLow:
		title = fmt.Sprintf("%s battery at %d%%", name, e.Level)
		left := ""
		if e.Minutes > 0 {
			left = "About " + Duration(e.Minutes) + " left on battery."
		}
		switch {
		case e.Sessions > 0 && left != "":
			body = left + " Plug it in to keep its " + sessions(e.Sessions) + " running."
		case e.Sessions > 0:
			body = "Plug it in to keep its " + sessions(e.Sessions) + " running."
		case left != "":
			body = left
		default:
			body = "Running on battery. Plug it in soon."
		}
	case KindCritical:
		title = fmt.Sprintf("%s battery at %d%%", name, e.Level)
		switch {
		case e.Stopping:
			body = "Stopping its " + sessions(e.Sessions) + " now, so no edit is cut off halfway."
		case e.Minutes > 0:
			body = "About " + Duration(e.Minutes) + " left. Plug it in now."
		default:
			body = "Plug it in now."
		}
	case KindStopped:
		title = "Stopped " + sessions(e.Sessions) + " on " + name
		if e.Sessions == 1 {
			body = "Reopen it from Recent once it has power."
		} else {
			body = "Reopen them from Recent once it has power."
		}
	case KindOffline:
		title = name + " went offline"
		body = fmt.Sprintf("Last seen at %s, on battery at %d%%. It may have run out or gone to sleep.", Clock(e.LastSeen, loc), e.Level)
	case KindOnline:
		title = name + " is back online"
		if e.OnBattery {
			body = fmt.Sprintf("On battery at %d%%.", e.Level)
		} else {
			body = onPower(e, "On power, charging from")
		}
	}
	return title, body
}

// onPower is the body for a machine on power: charging from a level (with the
// time to full when known), or holding it.
func onPower(e Event, charging string) string {
	if !e.Charging {
		return fmt.Sprintf("On power at %d%%, not charging.", e.Level)
	}
	s := fmt.Sprintf("%s %d%%", charging, e.Level)
	if e.Minutes > 0 {
		s += ", full in about " + Duration(e.Minutes)
	}
	return s + "."
}
