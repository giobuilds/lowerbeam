/** How much a model thinks before it answers. Auto leaves it to the model. */
export const EFFORTS = [['auto', 'Auto'], ['low', 'Low'], ['medium', 'Medium'], ['high', 'High']] as const

export type Effort = (typeof EFFORTS)[number][0]
