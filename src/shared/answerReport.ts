/**
 * A report about an answer, as a GitHub issue form with its fields filled in.
 *
 * Opening the form already hands GitHub what is in its address, so the answer
 * is only in it when the person asked for that.
 */
import { modelIdOf } from './served.js'

const FORM = 'https://github.com/giobuilds/lowerbeam/issues/new'
/** Windows need not open a web address of more than about 2,080 characters. */
const LONGEST = 2000

/** Field ids are those of `.github/ISSUE_TEMPLATE/answer_report.yml`. */
export function answerReportUrl(report: { version: string; model?: string; answer?: string }): string {
  const url = (answer: string): string => {
    const fields = {
      template: 'answer_report.yml',
      title: 'Answer report',
      version: report.version,
      model: Array.from(modelIdOf(report.model ?? '')).slice(0, 100).join(''),
      answer
    }
    return `${FORM}?${new URLSearchParams(Object.entries(fields).filter(([, value]) => value))}`
  }
  const whole = report.answer?.trim() ?? ''
  if (whole.length <= LONGEST && url(whole).length <= LONGEST) return url(whole)
  // By character, so that an emoji is never cut in half.
  const start = Array.from(whole.slice(0, LONGEST))
  while (start.length && url(`${start.join('')}…`).length > LONGEST) start.pop()
  return url(`${start.join('')}…`)
}
