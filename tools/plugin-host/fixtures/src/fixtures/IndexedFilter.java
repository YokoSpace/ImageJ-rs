package fixtures;

import ij.ImagePlus;
import ij.plugin.filter.PlugInFilter;
import ij.process.ImageProcessor;

public class IndexedFilter implements PlugInFilter {
    private boolean changePalette;

    public int setup(String arg, ImagePlus imp) {
        if (imp.getType() != ImagePlus.COLOR_256)
            throw new IllegalArgumentException("expected COLOR_256");
        changePalette = "change-palette".equals(arg);
        return DOES_8C;
    }

    public void run(ImageProcessor ip) {
        for (int i = 0; i < ip.getPixelCount(); i++)
            ip.set(i, ip.get(i) ^ 0xa5);
        if (changePalette)
            ip.invertLut();
    }
}
