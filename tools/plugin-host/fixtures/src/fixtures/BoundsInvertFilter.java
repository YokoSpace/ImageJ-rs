package fixtures;

import ij.ImagePlus;

/** Same bounding-box loop as RectInvertFilter, without SUPPORTS_MASKING. */
public class BoundsInvertFilter extends RectInvertFilter {
    public int setup(String arg, ImagePlus imp) {
        return DOES_8G;
    }
}
