import { describe, expect, it } from "vitest";
import type { CachedMeeting } from "./ipc";
import { NOW, TZ, sampleMeetings } from "../test/fixtures";
import {
  greeting,
  groupMeetings,
  localDayKey,
  meetingStatus,
  summaryLine,
} from "./meetings";

const get = (id: string): CachedMeeting => sampleMeetings.find((m) => m.id === id)!;

describe("groupMeetings", () => {
  it("next up is sprint planning in 10 min", () => {
    const g = groupMeetings(sampleMeetings, NOW, TZ);
    expect(g.nextUp?.id).toBe("sample-planning");
  });

  it("today puts all-day first", () => {
    const g = groupMeetings(sampleMeetings, NOW, TZ);
    expect(g.today.map((m) => m.id)).toEqual([
      "sample-freeze",
      "sample-standup",
      "sample-planning",
      "sample-auth",
      "sample-vendor",
      "sample-1on1",
    ]);
  });

  it("groups all-day event on its own date in UTC+5:30", () => {
    const allDay: CachedMeeting = {
      ...get("sample-freeze"),
      id: "x",
      start: "2026-12-07T18:30:00.000Z",
      end: "2026-12-08T18:30:00.000Z",
      allDayDate: "2026-12-08",
    };
    expect(localDayKey(allDay, TZ)).toBe("2026-12-08");
    const g = groupMeetings([allDay], NOW, TZ);
    expect(g.today).toEqual([]);
    expect(g.upcoming[0].label).toBe("Tomorrow");
    expect(g.upcoming[0].meetings[0].id).toBe("x");
  });

  it("labels upcoming days", () => {
    const g = groupMeetings(sampleMeetings, NOW, TZ);
    expect(g.upcoming.map((d) => d.label)).toEqual(["Tomorrow", "Wed 9 Dec", "Thu 10 Dec"]);
    expect(g.upcoming[0].day).toBe("2026-12-08");
  });
});

describe("meetingStatus", () => {
  it("declined shows Declined", () => {
    expect(meetingStatus(get("sample-vendor"), NOW)).toEqual({ text: "Declined", tone: "muted" });
  });
  it("cancelled shows Cancelled", () => {
    expect(meetingStatus(get("sample-arch"), NOW)).toEqual({ text: "Cancelled", tone: "muted" });
  });
  it("all day", () => {
    expect(meetingStatus(get("sample-freeze"), NOW).text).toBe("All day");
  });
  it("in N min within an hour", () => {
    expect(meetingStatus(get("sample-planning"), NOW)).toEqual({ text: "In 10 min", tone: "accent" });
  });
  it("empty when more than an hour away", () => {
    expect(meetingStatus(get("sample-auth"), NOW).text).toBe("");
  });
  it("no teams link suffix", () => {
    expect(meetingStatus(get("sample-1on1"), NOW).text).toBe("No Teams link");
    const soon = { ...get("sample-1on1"), start: "2026-12-07T05:40:00Z", end: "2026-12-07T06:10:00Z" };
    expect(meetingStatus(soon, NOW).text).toBe("In 10 min · No Teams link");
  });
  it("status Now during meeting", () => {
    const at = new Date("2026-12-07T05:45:00Z");
    expect(meetingStatus(get("sample-planning"), at)).toEqual({ text: "Now", tone: "accent" });
  });
  it("ended after end", () => {
    expect(meetingStatus(get("sample-standup"), NOW)).toEqual({ text: "Ended", tone: "muted" });
  });
});

describe("greeting", () => {
  it("morning with name", () => {
    expect(greeting(NOW, "Ada", TZ)).toBe("Good morning, Ada");
  });
  it("evening without", () => {
    expect(greeting(new Date("2026-12-07T14:00:00Z"), null, TZ)).toBe("Good evening, there");
  });
  it("afternoon", () => {
    expect(greeting(new Date("2026-12-07T09:00:00Z"), null, TZ)).toBe("Good afternoon, there");
  });
});

describe("summaryLine", () => {
  it("summary counts only remaining real meetings", () => {
    const g = groupMeetings(sampleMeetings, NOW, TZ);
    expect(summaryLine(g.today, NOW)).toBe("3 meetings left today");
  });
  it("singular and none", () => {
    const one = [get("sample-auth")];
    expect(summaryLine(one, NOW)).toBe("1 meeting left today");
    expect(summaryLine([], NOW)).toBe("No more meetings today");
  });
});
