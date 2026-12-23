/* Ids of Mixdesk (mixdesk.c and mixdesk.rc). */
#define IDR_MENU 100

#define IDM_PLAY_ALL 1001
#define IDM_STOP_ALL 1002
#define IDM_EXIT 1003

/* The controls of strip `i`, from 0: STRIP(i) + ID_... */
#define STRIP_MAX 8
#define STRIP(i) (2000 + 10 * (i))
#define ID_NAME 0
#define ID_VOLUME 1
#define ID_VOLUME_TEXT 2
#define ID_PAN 3
#define ID_PAN_TEXT 4
#define ID_MUTE 5
#define ID_PLAY 6

/* The sliders move in decibels. Volume: how far above silence, up to the
   file's own level at the right end; 0 is silent. Pan: how far from the
   left end; the side turned away from is quieter by the distance from the
   middle, and silent at the ends. */
#define VOLUME_FULL 60
#define VOLUME_PAGE 6
#define PAN_MIDDLE 40
#define PAN_PAGE 5
